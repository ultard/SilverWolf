use serde::Serialize;

use crate::command_kind::CommandKind;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProtocolReport {
    pub messages: Vec<MessageReport>,
    pub enums: Vec<EnumReport>,
}

pub struct ProtocolSummary {
    pub messages: usize,
    pub skipped_messages: Vec<String>,
    pub functions_scanned: usize,
    pub fields_with_offset: usize,
    pub fields_with_references: usize,
    pub cmd_id_registry: Option<String>,
    pub cmd_ids_found: usize,
    pub requests: usize,
    pub responses: usize,
    pub notifies: usize,
    pub enums: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageReport {
    pub name: String,
    pub cmd_id: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<CommandKind>,
    pub fields: Vec<FieldReport>,
    pub received_by: Vec<FunctionReference>,
    pub constructed_by: Vec<FunctionReference>,
    pub class_referenced_by: Vec<FunctionReference>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldReport {
    pub number: u32,
    pub name: String,
    pub client_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oneof: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoding: Option<WireEncoding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub packed: Option<bool>,
    pub offset: Option<String>,
    pub getter: Option<String>,
    pub setter: Option<String>,
    pub reads: Vec<FunctionReference>,
    pub writes: Vec<FunctionReference>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub value_flows: Vec<ValueFlowReport>,
}

impl FieldReport {
    pub fn has_references(&self) -> bool {
        !self.reads.is_empty() || !self.writes.is_empty()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WireEncoding {
    Varint,
    ZigZag,
    Fixed32,
    Fixed64,
    LengthDelimited,
}

#[derive(Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub struct ValueFlowReport {
    pub name: String,
    pub kind: FlowKind,
    pub declared_in: String,
    pub function: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub through_call: bool,
}

#[derive(Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[serde(rename_all = "camelCase")]
pub enum FlowKind {
    Property,
    ObjectField,
    MessageField,
    RowKey,
}

#[derive(Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub struct FunctionReference {
    pub name: String,
    pub rva: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_exact: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub strings: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StringReference {
    pub value: String,
    pub functions: Vec<FunctionReference>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnumReport {
    pub name: String,
    pub values: Vec<EnumValueReport>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnumValueReport {
    pub name: String,
    pub client_name: String,
    pub number: i64,
}
