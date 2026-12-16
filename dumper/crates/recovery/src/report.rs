use serde::Serialize;

use protocol::command_kind::CommandKind;
use protocol::report::WireEncoding;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryReport {
    pub capture_targets: Vec<CaptureTarget>,
    pub messages: Vec<MessageRecovery>,
}

pub struct RecoverySummary {
    pub packets: usize,
    pub packets_without_message: usize,
    pub excel_id_columns: usize,
    pub observed_fields: usize,
    pub observed_obfuscated_fields: usize,
    pub obfuscated_fields_with_suggestion: usize,
    pub obfuscated_messages_with_suggestion: usize,
    pub source_checks: Vec<SourceCheck>,
    pub consensus_names: usize,
    pub consensus_checks: Vec<SourceCheck>,
}

#[derive(Debug)]
pub struct SourceCheck {
    pub source: SuggestionSource,
    pub names_checked: usize,
    pub exact: usize,
    pub related: usize,
    pub applied: usize,
    pub applied_exact: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureTarget {
    pub message: String,
    pub cmd_id: u16,
    pub unnamed_fields: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageRecovery {
    pub name: String,
    pub cmd_id: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<CommandKind>,
    #[serde(skip_serializing_if = "is_zero")]
    pub sent: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub received: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub suggestions: Vec<NameSuggestion>,
    pub fields: Vec<FieldRecovery>,
}

impl MessageRecovery {
    pub fn is_captured(&self) -> bool {
        self.sent + self.received > 0
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldRecovery {
    pub number: u32,
    pub name: String,
    pub client_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oneof: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoding: Option<WireEncoding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub packed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observed: Option<ObservedValues>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub suggestions: Vec<NameSuggestion>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObservedValues {
    pub occurrences: usize,
    pub wire_types: Vec<u8>,
    pub distinct_numbers: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub numbers: Vec<u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_kind: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NameSuggestion {
    pub name: String,
    pub score: f64,
    pub source: SuggestionSource,
    pub evidence: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SuggestionSource {
    ExcelIdColumn,
    SharedValues,
    ValueFlow,
    CallFlow,
    RowLookup,
    FieldType,
    NamedFieldType,
    Reference,
    FlowClass,
    ClientCode,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}
