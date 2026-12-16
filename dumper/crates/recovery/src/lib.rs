mod capture_targets;
mod command_names;
mod field_names;
mod id_columns;
mod ida_names;
mod observations;
mod proto_writer;
mod references;
mod report;
mod reported_schema;
mod source_checks;
mod stats;
mod suggestions;

use std::collections::BTreeSet;

use protocol::is_obfuscated_name;
use protocol::report::ProtocolReport;
use session::Packet;

pub use id_columns::IdColumns;
pub use ida_names::{IdaName, ida_names};
pub use proto_writer::{RecoveredNames, recovered_names, write_proto};
pub use references::Reference;
pub use report::{
    CaptureTarget, FieldRecovery, MessageRecovery, NameSuggestion, ObservedValues, RecoveryReport, RecoverySummary,
    SourceCheck, SuggestionSource,
};
pub use stats::SchemaStats;

use observations::{FieldObservation, Observations};
use references::ReferenceVotes;
use reported_schema::ReportedSchema;
use suggestions::Suggester;

const SAMPLE_NUMBERS: usize = 8;
const SAMPLE_TEXTS: usize = 4;
const UNIX_SECONDS: (u64, u64) = (1_400_000_000, 2_100_000_000);
const UNIX_MILLISECONDS: (u64, u64) = (1_400_000_000_000, 2_100_000_000_000);
const MIN_CONSENSUS_REFERENCES: usize = 2;

pub struct RecoveryInput<'a> {
    pub report: &'a ProtocolReport,
    pub packets: &'a [Packet],
    pub id_columns: &'a IdColumns,
    pub references: &'a [Reference],
}

pub fn recover(input: &RecoveryInput) -> (RecoveryReport, RecoverySummary) {
    let schema = ReportedSchema::new(input.report);
    let observations = Observations::collect(&schema, input.packets);
    let reference_votes = ReferenceVotes::collect(&schema, input.references);
    let suggester = Suggester::new(&schema, &observations, input.id_columns, &reference_votes);

    let messages: Vec<MessageRecovery> = (0..schema.messages.len())
        .map(|message| message_recovery(&schema, &observations, &suggester, message))
        .collect();
    let summary = summary(&schema, &observations, input.id_columns, &reference_votes, &messages);
    let report = RecoveryReport {
        capture_targets: capture_targets::capture_targets(&schema, &messages),
        messages,
    };

    (report, summary)
}

fn message_recovery(
    schema: &ReportedSchema,
    observations: &Observations,
    suggester: &Suggester,
    message: usize,
) -> MessageRecovery {
    let report = &schema.messages[message];
    let sighting = observations.commands.get(&message);
    let suggestions = if is_obfuscated_name(&report.name) {
        suggester.message_suggestions(message)
    } else {
        Vec::new()
    };

    let fields = report
        .fields
        .iter()
        .map(|field| FieldRecovery {
            number: field.number,
            name: field.name.clone(),
            client_type: field.client_type.clone(),
            oneof: field.oneof.clone(),
            encoding: field.encoding,
            packed: field.packed,
            observed: observations.fields.get(&(message, field.number)).map(observed_values),
            suggestions: suggester.field_suggestions((message, field.number)),
        })
        .collect();

    MessageRecovery {
        name: report.name.clone(),
        cmd_id: report.cmd_id,
        kind: report.kind,
        sent: sighting.map_or(0, |sighting| sighting.sent),
        received: sighting.map_or(0, |sighting| sighting.received),
        suggestions,
        fields,
    }
}

fn observed_values(observation: &FieldObservation) -> ObservedValues {
    let numbers = &observation.numbers;

    ObservedValues {
        occurrences: observation.occurrences,
        wire_types: (0..8).filter(|bit| observation.wire_types & (1 << bit) != 0).collect(),
        distinct_numbers: numbers.len(),
        numbers: numbers.iter().copied().take(SAMPLE_NUMBERS).collect(),
        texts: observation.texts.iter().take(SAMPLE_TEXTS).cloned().collect(),
        value_kind: value_kind(numbers).map(str::to_owned),
    }
}

fn value_kind(numbers: &BTreeSet<u64>) -> Option<&'static str> {
    let is_within = |(earliest, latest): (u64, u64)| {
        !numbers.is_empty()
            && numbers
                .iter()
                .all(|&number| number == 0 || (earliest..=latest).contains(&number))
    };

    if is_within(UNIX_SECONDS) {
        return Some("unix seconds");
    }

    is_within(UNIX_MILLISECONDS).then_some("unix milliseconds")
}

fn summary(
    schema: &ReportedSchema,
    observations: &Observations,
    id_columns: &IdColumns,
    reference_votes: &ReferenceVotes,
    messages: &[MessageRecovery],
) -> RecoverySummary {
    let fields = || messages.iter().flat_map(|message| &message.fields);
    let obfuscated_fields = || fields().filter(|field| is_obfuscated_name(&field.name));
    let known_names = source_checks::known_names(schema);
    let consensus_names = reference_votes.consensus_names(schema, MIN_CONSENSUS_REFERENCES);

    RecoverySummary {
        packets: observations.packets,
        packets_without_message: observations.packets_without_message,
        excel_id_columns: id_columns.len(),
        observed_fields: fields().filter(|field| field.observed.is_some()).count(),
        observed_obfuscated_fields: obfuscated_fields().filter(|field| field.observed.is_some()).count(),
        obfuscated_fields_with_suggestion: obfuscated_fields()
            .filter(|field| !field.suggestions.is_empty())
            .count(),
        obfuscated_messages_with_suggestion: messages
            .iter()
            .filter(|message| is_obfuscated_name(&message.name) && !message.suggestions.is_empty())
            .count(),
        source_checks: source_checks::source_checks(schema, messages, &known_names, None),
        consensus_names: consensus_names.len(),
        consensus_checks: source_checks::source_checks(
            schema,
            messages,
            &consensus_names,
            Some(SuggestionSource::Reference),
        ),
    }
}
