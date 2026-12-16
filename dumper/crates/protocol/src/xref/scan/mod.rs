mod flows;
mod state;
mod steps;

use std::collections::HashMap;

use iced_x86::{Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};
use rayon::prelude::*;

use metadata::Metadata;
use metadata::model::UsageTarget;
use pe::Image;

use super::client_classes::ClientProtocol;
use super::functions::FunctionTable;
use super::members::MemberNames;
use super::statics::StaticFields;

use state::{TrackedValue, TypeState, is_stack_base};

const MAX_PASS_DEPTH: usize = 3;

const MAX_FUNCTION_SIZE: u32 = 256 * 1024;

const ARGUMENT_REGISTERS: [Register; 4] = [Register::RCX, Register::RDX, Register::R8, Register::R9];

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub enum AccessKind {
    Read,
    Write,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct FieldAccess {
    pub message: u32,
    pub field: u32,
    pub kind: AccessKind,
    pub is_exact: bool,
}

#[derive(Default)]
pub struct FunctionFacts {
    pub field_accesses: Vec<FieldAccess>,
    pub constructed_messages: Vec<u32>,
    pub referenced_messages: Vec<u32>,
    pub string_literals: Vec<u32>,
    pub callees: Vec<u32>,
    pub cmd_id_registrations: Vec<(u32, u16)>,
    pub value_flows: Vec<ValueFlow>,
    pub parameter_flows: Vec<(u8, FlowCounterpart)>,
    pub argument_passes: Vec<ArgumentPass>,
    pub named_arguments: Vec<NamedArgument>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub enum FlowSubject {
    MessageField { message: u32, field: u32 },
    Parameter(u8),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct ArgumentPass {
    pub subject: FlowSubject,
    pub callee: u32,
    pub position: u8,
}

#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct NamedArgument {
    pub counterpart: FlowCounterpart,
    pub callee: u32,
    pub position: u8,
}

#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct ValueFlow {
    pub message: u32,
    pub field: u32,
    pub counterpart: FlowCounterpart,
    pub through_call: bool,
}

#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub enum FlowCounterpart {
    Property { name: String, accessor: u32 },
    ObjectField { name: String, class: u32 },
    MessageField { message: u32, field: u32 },
    RowKey { row_class: u32, lookup: u32 },
}

pub struct CodeScan {
    pub facts: Vec<FunctionFacts>,
    pub string_literals: Vec<String>,
}

enum UsageSlot {
    MessageClass(u32),
    ObjectClass(u32),
    StringLiteral(u32),
}

enum AccessorTarget {
    Getter { message: u32, field: u32 },
    Setter { message: u32, field: u32 },
    Constructor { message: u32 },
}

struct ScanContext<'a> {
    image: &'a Image<'a>,
    functions: &'a FunctionTable,
    client: &'a ClientProtocol,
    members: &'a MemberNames,
    statics: &'a StaticFields,
    static_messages: Vec<Option<u32>>,
    field_by_offset: Vec<HashMap<u32, u32>>,
    accessor_by_rva: HashMap<u32, AccessorTarget>,
    usage_slot_by_rva: HashMap<u32, UsageSlot>,
    return_message: Vec<Option<u32>>,
}

impl CodeScan {
    pub fn run(
        metadata: &Metadata,
        functions: &FunctionTable,
        client: &ClientProtocol,
        members: &MemberNames,
        statics: &StaticFields,
    ) -> Self {
        let image = metadata.game_assembly();
        let (usage_slot_by_rva, string_literals) = index_usage_slots(metadata, client);
        let return_message = functions
            .functions
            .iter()
            .map(|function| {
                let signature = function.signature.as_ref()?;
                client.message_index(&signature.return_type).map(|index| index as u32)
            })
            .collect();

        let static_messages = statics
            .fields
            .iter()
            .map(|field| client.message_index(&field.type_name).map(|index| index as u32))
            .collect();

        let context = ScanContext {
            image: &image,
            functions,
            client,
            members,
            statics,
            static_messages,
            field_by_offset: field_offsets(client),
            accessor_by_rva: accessors(client),
            usage_slot_by_rva,
            return_message,
        };

        let mut facts: Vec<FunctionFacts> = (0..functions.functions.len())
            .into_par_iter()
            .map(|index| context.scan_function(index))
            .collect();
        add_passed_flows(&mut facts);

        Self { facts, string_literals }
    }
}

fn add_passed_flows(facts: &mut [FunctionFacts]) {
    let passed: Vec<Vec<ValueFlow>> = facts.par_iter().map(|function| passed_flows(facts, function)).collect();

    for (function, flows) in facts.iter_mut().zip(passed) {
        function.value_flows.extend(flows);
        function.value_flows.sort_unstable();
        function.value_flows.dedup();
    }
}

fn passed_flows(facts: &[FunctionFacts], function: &FunctionFacts) -> Vec<ValueFlow> {
    let mut flows = filled_fields(facts, function);

    for pass in &function.argument_passes {
        let FlowSubject::MessageField { message, field } = pass.subject else {
            continue;
        };

        let counterparts = parameter_counterparts(facts, pass.callee, pass.position, MAX_PASS_DEPTH);
        let is_copy_within_field =
            |counterpart: &FlowCounterpart| *counterpart == FlowCounterpart::MessageField { message, field };

        flows.extend(
            counterparts
                .into_iter()
                .filter(|counterpart| !is_copy_within_field(counterpart))
                .map(|counterpart| ValueFlow {
                    message,
                    field,
                    counterpart,
                    through_call: true,
                }),
        );
    }

    flows
}

fn filled_fields(facts: &[FunctionFacts], function: &FunctionFacts) -> Vec<ValueFlow> {
    let mut flows = Vec::new();

    for argument in &function.named_arguments {
        let counterparts = parameter_counterparts(facts, argument.callee, argument.position, MAX_PASS_DEPTH);

        for counterpart in counterparts {
            let FlowCounterpart::MessageField { message, field } = counterpart else {
                continue;
            };

            flows.push(ValueFlow {
                message,
                field,
                counterpart: argument.counterpart.clone(),
                through_call: true,
            });
        }
    }

    flows
}

fn parameter_counterparts(facts: &[FunctionFacts], function: u32, position: u8, depth: usize) -> Vec<FlowCounterpart> {
    let callee = &facts[function as usize];
    let mut counterparts: Vec<FlowCounterpart> = callee
        .parameter_flows
        .iter()
        .filter(|(parameter, _)| *parameter == position)
        .map(|(_, counterpart)| counterpart.clone())
        .collect();

    if depth == 0 {
        return counterparts;
    }

    for pass in &callee.argument_passes {
        if pass.subject == FlowSubject::Parameter(position) {
            counterparts.extend(parameter_counterparts(facts, pass.callee, pass.position, depth - 1));
        }
    }

    counterparts
}

fn index_usage_slots(metadata: &Metadata, client: &ClientProtocol) -> (HashMap<u32, UsageSlot>, Vec<String>) {
    let mut string_literals = Vec::new();
    let mut usage_slot_by_rva = HashMap::new();

    for usage in metadata.usages() {
        let Ok(rva) = u32::try_from(usage.slot) else { continue };
        let slot = match &usage.target {
            UsageTarget::TypeInfo(type_ref) => {
                let Some(class) = metadata.type_ref(*type_ref).and_then(|type_ref| type_ref.definition()) else {
                    continue;
                };

                match client.message_of_class(class) {
                    Some(message) => UsageSlot::MessageClass(message as u32),
                    None => UsageSlot::ObjectClass(class.index() as u32),
                }
            }
            UsageTarget::StringLiteral(value) => {
                string_literals.push(value.clone());
                UsageSlot::StringLiteral(string_literals.len() as u32 - 1)
            }
            UsageTarget::Method(_) | UsageTarget::MethodSpec { .. } => continue,
        };

        usage_slot_by_rva.insert(rva, slot);
    }

    (usage_slot_by_rva, string_literals)
}

fn field_offsets(client: &ClientProtocol) -> Vec<HashMap<u32, u32>> {
    client
        .messages
        .iter()
        .map(|message| {
            message
                .fields
                .iter()
                .enumerate()
                .filter_map(|(field_index, field)| Some((field.offset?, field_index as u32)))
                .collect()
        })
        .collect()
}

fn accessors(client: &ClientProtocol) -> HashMap<u32, AccessorTarget> {
    let mut accessor_by_rva = HashMap::new();

    for (message_index, client_message) in client.messages.iter().enumerate() {
        let message = message_index as u32;

        for (field_index, client_field) in client_message.fields.iter().enumerate() {
            let field = field_index as u32;
            let getter = client_field
                .getter_rva
                .map(|rva| (rva, AccessorTarget::Getter { message, field }));
            let setter = client_field
                .setter_rva
                .map(|rva| (rva, AccessorTarget::Setter { message, field }));

            accessor_by_rva.extend(getter.into_iter().chain(setter));
        }

        for &rva in &client_message.constructor_rvas {
            accessor_by_rva.insert(rva, AccessorTarget::Constructor { message });
        }
    }

    accessor_by_rva
}

impl ScanContext<'_> {
    fn scan_function(&self, function_index: usize) -> FunctionFacts {
        let function = &self.functions.functions[function_index];
        let size = self.functions.size_of(function_index, MAX_FUNCTION_SIZE);
        let Some(code) = self.image.bytes_in_section(function.rva, size as usize) else {
            return FunctionFacts::default();
        };

        let mut facts = FunctionFacts::default();
        let mut state = self.entry_state(function_index);
        let mut decoder = Decoder::with_ip(64, code, u64::from(function.rva), DecoderOptions::NONE);
        let mut instruction = Instruction::default();

        while decoder.can_decode() {
            decoder.decode_out(&mut instruction);
            if instruction.is_invalid() {
                continue;
            }

            self.record_usage_slot(&instruction, &mut facts);
            self.record_field_access(&instruction, &state, &mut facts);
            self.record_value_flow(&instruction, function_index, &state, &mut facts);
            self.step(&instruction, function_index, &mut state, &mut facts);
        }

        facts.field_accesses.sort_unstable();
        facts.field_accesses.dedup();
        facts.cmd_id_registrations.sort_unstable();
        facts.cmd_id_registrations.dedup();
        facts.value_flows.sort_unstable();
        facts.value_flows.dedup();
        facts.parameter_flows.sort_unstable();
        facts.parameter_flows.dedup();
        facts.argument_passes.sort_unstable();
        facts.argument_passes.dedup();
        facts.named_arguments.sort_unstable();
        facts.named_arguments.dedup();
        for list in [
            &mut facts.constructed_messages,
            &mut facts.referenced_messages,
            &mut facts.string_literals,
            &mut facts.callees,
        ] {
            list.sort_unstable();
            list.dedup();
        }

        facts
    }

    fn entry_state(&self, function_index: usize) -> TypeState {
        let mut state = TypeState::default();
        let Some(signature) = &self.functions.functions[function_index].signature else {
            return state;
        };

        if !signature.is_static {
            state.set_object(Register::RCX, Some(signature.declaring_type as u32));
        }

        // The `this` argument takes rcx, so declared parameters start one register later.
        let first_register = usize::from(!signature.is_static);
        let registers = ARGUMENT_REGISTERS.iter().skip(first_register);
        let parameters = signature.parameter_types.iter().zip(&signature.parameter_classes);
        for (position, (register, (parameter_type, &class))) in registers.zip(parameters).enumerate() {
            let message = self.client.message_index(parameter_type).map(|index| index as u32);
            state.overwrite(*register, message);
            if message.is_none() {
                state.set_object(*register, class.map(|class| class as u32));
            }

            let parameter = u8::try_from(position).ok().map(TrackedValue::Parameter);
            state.set_value(*register, parameter);
        }

        state
    }

    fn usage_slot(&self, instruction: &Instruction) -> Option<&UsageSlot> {
        if !instruction.is_ip_rel_memory_operand() {
            return None;
        }

        let rva = u32::try_from(instruction.ip_rel_memory_address()).ok()?;

        self.usage_slot_by_rva.get(&rva)
    }

    fn message_class_slot(&self, instruction: &Instruction) -> Option<u32> {
        match self.usage_slot(instruction)? {
            UsageSlot::MessageClass(message) => Some(*message),
            UsageSlot::ObjectClass(_) | UsageSlot::StringLiteral(_) => None,
        }
    }

    fn object_class_slot(&self, instruction: &Instruction) -> Option<u32> {
        match self.usage_slot(instruction)? {
            UsageSlot::ObjectClass(class) => Some(*class),
            UsageSlot::MessageClass(_) | UsageSlot::StringLiteral(_) => None,
        }
    }

    fn record_usage_slot(&self, instruction: &Instruction, facts: &mut FunctionFacts) {
        match self.usage_slot(instruction) {
            Some(UsageSlot::MessageClass(message)) => facts.referenced_messages.push(*message),
            Some(UsageSlot::StringLiteral(literal)) => facts.string_literals.push(*literal),
            Some(UsageSlot::ObjectClass(_)) | None => {}
        }
    }

    fn record_field_access(&self, instruction: &Instruction, state: &TypeState, facts: &mut FunctionFacts) {
        let Some(memory_operand) = (0..instruction.op_count()).find(|&i| instruction.op_kind(i) == OpKind::Memory)
        else {
            return;
        };

        let base = instruction.memory_base();
        if instruction.memory_index() != Register::None || is_stack_base(base) {
            return;
        }

        let Some(message) = state.instance(base) else { return };
        let Ok(offset) = u32::try_from(instruction.memory_displacement64()) else {
            return;
        };
        let Some(&field) = self.field_by_offset[message as usize].get(&offset) else {
            return;
        };

        let is_write =
            memory_operand == 0 && steps::writes_first_operand(instruction) || instruction.mnemonic() == Mnemonic::Lea;
        let kind = if is_write { AccessKind::Write } else { AccessKind::Read };
        facts.field_accesses.push(FieldAccess {
            message,
            field,
            kind,
            is_exact: false,
        });
    }
}
