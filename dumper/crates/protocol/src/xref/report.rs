use std::collections::{BTreeSet, HashMap, HashSet};

use crate::command_kind::{CommandKind, command_kinds};
use crate::report::{
    EnumReport, EnumValueReport, FieldReport, FlowKind, FunctionReference, MessageReport, ProtocolReport,
    ProtocolSummary, StringReference, ValueFlowReport,
};

use super::client_classes::{ClientEnum, ClientProtocol};
use super::functions::FunctionTable;
use super::members::MemberNames;
use super::scan::{AccessKind, CodeScan, FlowCounterpart, FunctionFacts, ValueFlow};

const STRINGS_PER_FUNCTION: usize = 8;

pub struct Findings<'a> {
    pub client: &'a ClientProtocol,
    pub functions: &'a FunctionTable,
    pub members: &'a MemberNames,
    pub scan: &'a CodeScan,
}

#[derive(Default)]
struct MessageReferences {
    reads: HashMap<u32, BTreeSet<(usize, bool)>>,
    writes: HashMap<u32, BTreeSet<(usize, bool)>>,
    value_flows: HashMap<u32, BTreeSet<(FlowCounterpart, bool, usize)>>,
    received_by: BTreeSet<usize>,
    constructed_by: BTreeSet<usize>,
    class_referenced_by: BTreeSet<usize>,
}

struct CmdIdRegistry {
    function_index: usize,
    cmd_id_by_message: HashMap<u32, u16>,
}

impl Findings<'_> {
    pub fn protocol_report(&self) -> (ProtocolReport, ProtocolSummary) {
        let references = self.collect_references();
        let registry = self.cmd_id_registry();

        let mut messages: Vec<MessageReport> = references
            .into_iter()
            .enumerate()
            .map(|(message_index, references)| {
                let cmd_id = registry
                    .as_ref()
                    .and_then(|registry| registry.cmd_id_by_message.get(&(message_index as u32)).copied());

                self.message_report(message_index, cmd_id, references)
            })
            .collect();

        let kinds = command_kinds(&messages);

        for (message, kind) in messages.iter_mut().zip(kinds) {
            message.kind = kind;
        }

        let summary = self.summary(&messages, registry.as_ref());
        let report = ProtocolReport {
            messages,
            enums: self.client.enums.iter().map(enum_report).collect(),
        };

        (report, summary)
    }

    pub fn string_report(&self) -> Vec<StringReference> {
        let mut functions_by_string: Vec<Vec<usize>> = vec![Vec::new(); self.scan.string_literals.len()];

        for (function_index, facts) in self.scan.facts.iter().enumerate() {
            for &literal in &facts.string_literals {
                functions_by_string[literal as usize].push(function_index);
            }
        }

        self.scan
            .string_literals
            .iter()
            .zip(functions_by_string)
            .filter(|(_, functions)| !functions.is_empty())
            .map(|(value, functions)| StringReference {
                value: value.clone(),
                functions: functions
                    .into_iter()
                    .map(|index| self.function_reference(index, false, 0))
                    .collect(),
            })
            .collect()
    }

    /// The client registers every command message in one table, so the function with the most registrations is that
    /// table. A message registered under two ids is left out rather than guessed.
    fn cmd_id_registry(&self) -> Option<CmdIdRegistry> {
        let (function_index, facts) = self
            .scan
            .facts
            .iter()
            .enumerate()
            .max_by_key(|(_, facts)| facts.cmd_id_registrations.len())
            .filter(|(_, facts)| !facts.cmd_id_registrations.is_empty())?;

        let mut cmd_ids_by_message: HashMap<u32, Vec<u16>> = HashMap::new();

        for &(message, cmd_id) in &facts.cmd_id_registrations {
            cmd_ids_by_message.entry(message).or_default().push(cmd_id);
        }

        let cmd_id_by_message = cmd_ids_by_message
            .into_iter()
            .filter_map(|(message, cmd_ids)| match cmd_ids.as_slice() {
                [cmd_id] => Some((message, *cmd_id)),
                _ => None,
            })
            .collect();

        Some(CmdIdRegistry {
            function_index,
            cmd_id_by_message,
        })
    }

    fn collect_references(&self) -> Vec<MessageReferences> {
        let mut references: Vec<MessageReferences> = (0..self.client.messages.len())
            .map(|_| MessageReferences::default())
            .collect();
        let codec_functions = self.codec_functions();

        for (function_index, facts) in self.scan.facts.iter().enumerate() {
            if codec_functions.contains(&function_index) {
                continue;
            }

            record_facts(&mut references, function_index, facts);
        }

        for (function_index, function) in self.functions.functions.iter().enumerate() {
            let Some(signature) = &function.signature else { continue };
            if codec_functions.contains(&function_index) {
                continue;
            }

            let received = signature
                .parameter_types
                .iter()
                .filter_map(|parameter_type| self.client.message_index(parameter_type));

            for message in received {
                references[message].received_by.insert(function_index);
            }
        }

        references
    }

    fn codec_functions(&self) -> HashSet<usize> {
        self.functions
            .functions
            .iter()
            .enumerate()
            .filter(|(_, function)| self.client.message_index(function.declaring_type_name()).is_some())
            .map(|(index, _)| index)
            .collect()
    }

    fn message_report(
        &self,
        message_index: usize,
        cmd_id: Option<u16>,
        references: MessageReferences,
    ) -> MessageReport {
        let client_message = &self.client.messages[message_index];
        let fields = client_message
            .fields
            .iter()
            .enumerate()
            .map(|(field_index, field)| {
                let key = field_index as u32;

                FieldReport {
                    number: field.number,
                    name: field.property_name.clone(),
                    client_type: field.type_name.clone(),
                    oneof: field.oneof.clone(),
                    encoding: field.encoding.map(|encoding| encoding.encoding),
                    packed: field.encoding.and_then(|encoding| encoding.packed),
                    offset: field.offset.map(hex),
                    getter: field.getter_rva.map(hex),
                    setter: field.setter_rva.map(hex),
                    reads: self.accessing_functions(references.reads.get(&key)),
                    writes: self.accessing_functions(references.writes.get(&key)),
                    value_flows: self.value_flows(references.value_flows.get(&key)),
                }
            })
            .collect();

        MessageReport {
            name: client_message.name.clone(),
            cmd_id,
            kind: None,
            fields,
            received_by: self.function_references(&references.received_by),
            constructed_by: self.function_references(&references.constructed_by),
            class_referenced_by: self.function_references(&references.class_referenced_by),
        }
    }

    fn value_flows(&self, flows: Option<&BTreeSet<(FlowCounterpart, bool, usize)>>) -> Vec<ValueFlowReport> {
        let mut reports: Vec<ValueFlowReport> = flows
            .into_iter()
            .flatten()
            .map(|(counterpart, through_call, function_index)| {
                self.value_flow_report(counterpart, *through_call, *function_index)
            })
            .collect();
        reports.sort();
        reports.dedup();

        reports
    }

    fn value_flow_report(
        &self,
        counterpart: &FlowCounterpart,
        through_call: bool,
        function_index: usize,
    ) -> ValueFlowReport {
        let function_name = |function_index: u32| self.functions.functions[function_index as usize].name.clone();
        let type_name = |class: u32| self.members.type_name(class as usize).to_owned();

        let (name, kind, declared_in) = match counterpart {
            FlowCounterpart::Property { name, accessor } => {
                let declaring_type = self.functions.functions[*accessor as usize].declaring_type_name();
                (name.clone(), FlowKind::Property, declaring_type.to_owned())
            }
            FlowCounterpart::ObjectField { name, class } => (name.clone(), FlowKind::ObjectField, type_name(*class)),
            FlowCounterpart::RowKey { row_class, lookup } => {
                (type_name(*row_class), FlowKind::RowKey, function_name(*lookup))
            }
            FlowCounterpart::MessageField { message, field } => {
                let message = &self.client.messages[*message as usize];
                let field = &message.fields[*field as usize];

                (
                    field.property_name.clone(),
                    FlowKind::MessageField,
                    message.name.clone(),
                )
            }
        };

        ValueFlowReport {
            name,
            kind,
            declared_in,
            function: function_name(function_index as u32),
            through_call,
        }
    }

    fn accessing_functions(&self, accesses: Option<&BTreeSet<(usize, bool)>>) -> Vec<FunctionReference> {
        let mut is_exact_by_function: HashMap<usize, bool> = HashMap::new();

        for &(function_index, is_exact) in accesses.into_iter().flatten() {
            *is_exact_by_function.entry(function_index).or_default() |= is_exact;
        }

        let mut references: Vec<FunctionReference> = is_exact_by_function
            .into_iter()
            .map(|(function_index, is_exact)| self.function_reference(function_index, is_exact, STRINGS_PER_FUNCTION))
            .collect();
        references.sort();

        references
    }

    fn function_references(&self, function_indices: &BTreeSet<usize>) -> Vec<FunctionReference> {
        let mut references: Vec<FunctionReference> = function_indices
            .iter()
            .map(|&index| self.function_reference(index, false, STRINGS_PER_FUNCTION))
            .collect();
        references.sort();

        references
    }

    fn function_reference(&self, function_index: usize, is_exact: bool, string_count: usize) -> FunctionReference {
        let function = &self.functions.functions[function_index];
        let strings = self.scan.facts[function_index]
            .string_literals
            .iter()
            .take(string_count)
            .map(|&literal| self.scan.string_literals[literal as usize].clone())
            .collect();

        FunctionReference {
            name: function.name.clone(),
            rva: hex(function.rva),
            is_exact,
            strings,
        }
    }

    fn summary(&self, messages: &[MessageReport], registry: Option<&CmdIdRegistry>) -> ProtocolSummary {
        let fields = messages.iter().flat_map(|message| &message.fields);
        let of_kind = |kind| messages.iter().filter(|message| message.kind == Some(kind)).count();

        ProtocolSummary {
            messages: self.client.messages.len(),
            skipped_messages: self.client.skipped_messages.clone(),
            functions_scanned: self.functions.functions.len(),
            fields_with_offset: fields.clone().filter(|field| field.offset.is_some()).count(),
            fields_with_references: fields.filter(|field| field.has_references()).count(),
            cmd_id_registry: registry.map(|registry| self.functions.functions[registry.function_index].name.clone()),
            cmd_ids_found: registry.map_or(0, |registry| registry.cmd_id_by_message.len()),
            requests: of_kind(CommandKind::Request),
            responses: of_kind(CommandKind::Response),
            notifies: of_kind(CommandKind::Notify),
            enums: self.client.enums.len(),
        }
    }
}

fn enum_report(client_enum: &ClientEnum) -> EnumReport {
    let values = client_enum
        .values
        .iter()
        .map(|(client_name, number)| EnumValueReport {
            name: format!("{}_{client_name}", client_enum.name),
            client_name: client_name.clone(),
            number: *number,
        })
        .collect();

    EnumReport {
        name: client_enum.name.clone(),
        values,
    }
}

fn record_facts(references: &mut [MessageReferences], function_index: usize, facts: &FunctionFacts) {
    for access in &facts.field_accesses {
        let message = &mut references[access.message as usize];
        let by_field = match access.kind {
            AccessKind::Read => &mut message.reads,
            AccessKind::Write => &mut message.writes,
        };

        by_field
            .entry(access.field)
            .or_default()
            .insert((function_index, access.is_exact));
    }

    for flow in &facts.value_flows {
        record_value_flow(references, function_index, flow);
    }

    for &message in &facts.constructed_messages {
        references[message as usize].constructed_by.insert(function_index);
    }

    for &message in &facts.referenced_messages {
        references[message as usize].class_referenced_by.insert(function_index);
    }
}

fn record_value_flow(references: &mut [MessageReferences], function_index: usize, flow: &ValueFlow) {
    let mut record = |message: u32, field: u32, counterpart: FlowCounterpart| {
        references[message as usize]
            .value_flows
            .entry(field)
            .or_default()
            .insert((counterpart, flow.through_call, function_index));
    };

    record(flow.message, flow.field, flow.counterpart.clone());

    if let FlowCounterpart::MessageField { message, field } = flow.counterpart {
        let reverse = FlowCounterpart::MessageField {
            message: flow.message,
            field: flow.field,
        };
        record(message, field, reverse);
    }
}

fn hex(value: u32) -> String {
    format!("0x{value:X}")
}
