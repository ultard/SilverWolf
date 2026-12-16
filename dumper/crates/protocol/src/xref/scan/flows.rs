use iced_x86::{Instruction, Mnemonic, OpKind, Register};

use crate::is_obfuscated_name;
use crate::naming::{self, readable_name};

use super::state::{TrackedValue, TypeState, is_stack_base};
use super::{
    ARGUMENT_REGISTERS, AccessorTarget, ArgumentPass, FlowCounterpart, FlowSubject, FunctionFacts, NamedArgument,
    ScanContext, ValueFlow,
};

const GETTER_PREFIX: &str = "get_";
const SETTER_PREFIX: &str = "set_";
const GAME_NAMESPACE: &str = "RPG.";

struct Flow {
    subject: FlowSubject,
    counterpart: FlowCounterpart,
}

struct Argument {
    callee: usize,
    position: u8,
    value: TrackedValue,
}

impl FlowSubject {
    fn of(value: TrackedValue) -> Option<Self> {
        match value {
            TrackedValue::MessageField { message, field } => Some(Self::MessageField { message, field }),
            TrackedValue::Parameter(position) => Some(Self::Parameter(position)),
            TrackedValue::Property(_) | TrackedValue::ObjectField { .. } | TrackedValue::StaticField(_) => None,
        }
    }
}

impl ScanContext<'_> {
    pub(super) fn record_value_flow(
        &self,
        instruction: &Instruction,
        function_index: usize,
        state: &TypeState,
        facts: &mut FunctionFacts,
    ) {
        let flows = match (instruction.mnemonic(), instruction.op0_kind(), instruction.op1_kind()) {
            (Mnemonic::Call, ..) => self.call_flows(instruction, state, facts),
            (Mnemonic::Jmp, ..) => self.tail_call_flows(instruction, function_index, state, facts),
            (Mnemonic::Ret, ..) => self
                .return_flow(instruction, function_index, state)
                .into_iter()
                .collect(),
            (Mnemonic::Mov, OpKind::Memory, OpKind::Register) => {
                self.store_flow(instruction, state).into_iter().collect()
            }
            (Mnemonic::Cmp, ..) => self.comparison_flow(instruction, state).into_iter().collect(),
            _ => Vec::new(),
        };

        flows.into_iter().for_each(|flow| record_flow(flow, facts));
    }

    fn tail_call_flows(
        &self,
        instruction: &Instruction,
        function_index: usize,
        state: &TypeState,
        facts: &mut FunctionFacts,
    ) -> Vec<Flow> {
        let flows = self.call_flows(instruction, state, facts);
        if !flows.is_empty() {
            return flows;
        }

        self.return_flow(instruction, function_index, state)
            .into_iter()
            .collect()
    }

    fn call_flows(&self, instruction: &Instruction, state: &TypeState, facts: &mut FunctionFacts) -> Vec<Flow> {
        let Some(target) = self.branch_target(instruction, state) else {
            return Vec::new();
        };

        if let Some(&AccessorTarget::Setter { message, field }) = self.accessor_by_rva.get(&target) {
            return state
                .value(Register::RDX)
                .and_then(|value| self.message_field_flow(message, field, value))
                .into_iter()
                .collect();
        }

        let mut flows = Vec::new();

        for argument in self.arguments(target, state) {
            let Some(subject) = FlowSubject::of(argument.value) else {
                self.record_named_argument(&argument, facts);
                continue;
            };

            let Some(counterpart) = self.argument_counterpart(argument.callee, argument.position) else {
                if !self.is_game_code(argument.callee) {
                    continue;
                }

                facts.argument_passes.push(ArgumentPass {
                    subject,
                    callee: argument.callee as u32,
                    position: argument.position,
                });
                continue;
            };

            flows.push(Flow { subject, counterpart });
        }

        flows
    }

    fn record_named_argument(&self, argument: &Argument, facts: &mut FunctionFacts) {
        let is_plain_parameter = self.argument_counterpart(argument.callee, argument.position).is_none();
        if !is_plain_parameter || !self.is_game_code(argument.callee) {
            return;
        }

        let Some(counterpart) = self.counterpart(argument.value) else {
            return;
        };

        facts.named_arguments.push(NamedArgument {
            counterpart,
            callee: argument.callee as u32,
            position: argument.position,
        });
    }

    fn message_field_flow(&self, message: u32, field: u32, value: TrackedValue) -> Option<Flow> {
        let field_counterpart = FlowCounterpart::MessageField { message, field };

        if let TrackedValue::Parameter(position) = value {
            return Some(Flow {
                subject: FlowSubject::Parameter(position),
                counterpart: field_counterpart,
            });
        }

        Some(Flow {
            subject: FlowSubject::MessageField { message, field },
            counterpart: self.counterpart(value)?,
        })
    }

    fn arguments(&self, target: u32, state: &TypeState) -> Vec<Argument> {
        let Some(callee) = self.functions.index_of(target) else {
            return Vec::new();
        };
        let Some(signature) = &self.functions.functions[callee].signature else {
            return Vec::new();
        };

        let first_register = usize::from(!signature.is_static);
        let registers = ARGUMENT_REGISTERS.iter().skip(first_register);

        registers
            .zip(0..signature.parameter_types.len())
            .filter_map(|(&register, position)| {
                Some(Argument {
                    callee,
                    position: u8::try_from(position).ok()?,
                    value: state.value(register)?,
                })
            })
            .collect()
    }

    fn argument_counterpart(&self, callee: usize, position: u8) -> Option<FlowCounterpart> {
        if position != 0 {
            return None;
        }

        if let Some(property) = self.setter_name(callee) {
            return Some(FlowCounterpart::Property {
                name: property.to_owned(),
                accessor: callee as u32,
            });
        }

        let signature = self.functions.functions[callee].signature.as_ref()?;
        let row_class = signature.return_class.filter(|&class| self.is_row_class(class))?;

        Some(FlowCounterpart::RowKey {
            row_class: row_class as u32,
            lookup: callee as u32,
        })
    }

    fn is_game_code(&self, function_index: usize) -> bool {
        let declaring_type = self.functions.functions[function_index].declaring_type_name();
        let outer_type = declaring_type.split('.').next().unwrap_or(declaring_type);

        declaring_type.starts_with(GAME_NAMESPACE) || is_obfuscated_name(outer_type)
    }

    fn is_row_class(&self, class: usize) -> bool {
        naming::is_row_class(self.members.type_name(class))
    }

    fn return_flow(&self, instruction: &Instruction, function_index: usize, state: &TypeState) -> Option<Flow> {
        let name = self.getter_name(function_index)?;
        let returned = match instruction.mnemonic() {
            Mnemonic::Jmp => self.tail_called_getter(instruction)?,
            _ => state.value(Register::RAX)?,
        };
        let TrackedValue::MessageField { message, field } = returned else {
            return None;
        };

        Some(Flow {
            subject: FlowSubject::MessageField { message, field },
            counterpart: FlowCounterpart::Property {
                name: name.to_owned(),
                accessor: function_index as u32,
            },
        })
    }

    fn tail_called_getter(&self, instruction: &Instruction) -> Option<TrackedValue> {
        let target = u32::try_from(instruction.near_branch_target()).ok()?;
        let &AccessorTarget::Getter { message, field } = self.accessor_by_rva.get(&target)? else {
            return None;
        };

        Some(TrackedValue::MessageField { message, field })
    }

    fn comparison_flow(&self, instruction: &Instruction, state: &TypeState) -> Option<Flow> {
        let left = self.operand_value(instruction, 0, state)?;
        let right = self.operand_value(instruction, 1, state)?;

        let left_flow = FlowSubject::of(left).zip(self.counterpart(right));
        let (subject, counterpart) = left_flow.or_else(|| FlowSubject::of(right).zip(self.counterpart(left)))?;

        Some(Flow { subject, counterpart })
    }

    fn operand_value(&self, instruction: &Instruction, operand: u32, state: &TypeState) -> Option<TrackedValue> {
        match instruction.op_kind(operand) {
            OpKind::Register => state.value(instruction.op_register(operand)),
            OpKind::Memory => self.loaded_value(instruction, state),
            _ => None,
        }
    }

    fn store_flow(&self, instruction: &Instruction, state: &TypeState) -> Option<Flow> {
        let value = state.value(instruction.op1_register())?;
        if let Some(field) = self.static_field(instruction, state) {
            let field = u32::try_from(field).ok()?;

            return Some(Flow {
                subject: FlowSubject::of(value)?,
                counterpart: self.counterpart(TrackedValue::StaticField(field))?,
            });
        }

        let base = instruction.memory_base();
        if instruction.memory_index() != Register::None || !base.is_gpr64() || is_stack_base(base) {
            return None;
        }

        let offset = u32::try_from(instruction.memory_displacement64()).ok()?;
        if let Some(message) = state.instance(base) {
            let field = *self.field_by_offset[message as usize].get(&offset)?;

            return self.message_field_flow(message, field, value);
        }

        let subject = FlowSubject::of(value)?;
        let class = state.object(base)?;
        let name = self.members.field(class as usize, offset)?;

        Some(Flow {
            subject,
            counterpart: FlowCounterpart::ObjectField {
                name: name.to_owned(),
                class,
            },
        })
    }

    fn counterpart(&self, value: TrackedValue) -> Option<FlowCounterpart> {
        let counterpart = match value {
            TrackedValue::MessageField { message, field } => FlowCounterpart::MessageField { message, field },
            TrackedValue::Property(getter) => FlowCounterpart::Property {
                name: self.getter_name(getter as usize)?.to_owned(),
                accessor: getter,
            },
            TrackedValue::ObjectField { class, offset } => FlowCounterpart::ObjectField {
                name: self.members.field(class as usize, offset)?.to_owned(),
                class,
            },
            TrackedValue::StaticField(field) => {
                let field = &self.statics.fields[field as usize];
                if !self.members.type_name(field.class).starts_with(GAME_NAMESPACE) {
                    return None;
                }

                FlowCounterpart::ObjectField {
                    name: field.name.clone()?,
                    class: u32::try_from(field.class).ok()?,
                }
            }
            TrackedValue::Parameter(_) => return None,
        };

        Some(counterpart)
    }

    pub(super) fn getter_name(&self, function_index: usize) -> Option<&str> {
        self.property_name(function_index, GETTER_PREFIX)
    }

    fn setter_name(&self, function_index: usize) -> Option<&str> {
        self.property_name(function_index, SETTER_PREFIX)
    }

    fn property_name(&self, function_index: usize, prefix: &str) -> Option<&str> {
        let function = &self.functions.functions[function_index];

        if self.client.message_index(function.declaring_type_name()).is_some() {
            return None;
        }

        readable_name(function.method_name().strip_prefix(prefix)?)
    }
}

fn record_flow(flow: Flow, facts: &mut FunctionFacts) {
    let Flow { subject, counterpart } = flow;

    match subject {
        FlowSubject::Parameter(position) => facts.parameter_flows.push((position, counterpart)),
        FlowSubject::MessageField { message, field } => {
            let is_copy_within_field = counterpart == FlowCounterpart::MessageField { message, field };
            if is_copy_within_field {
                return;
            }

            facts.value_flows.push(ValueFlow {
                message,
                field,
                counterpart,
                through_call: false,
            });
        }
    }
}
