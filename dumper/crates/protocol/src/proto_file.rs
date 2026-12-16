use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use crate::is_obfuscated_name;

use crate::client_type::{self, ClientType};
use crate::command_kind::CommandKind;
use crate::naming::snake_case;
use crate::report::{EnumReport, FieldReport, MessageReport, ProtocolReport, WireEncoding};

const FIXED32_WIRE_TYPE: u8 = 5;
const FIXED64_WIRE_TYPE: u8 = 1;
const CASE_PROPERTY_SUFFIX: &str = "Case";

pub const SYNTAX_LINE: &str = "syntax = \"proto3\";\n";

pub struct WrittenMessage<'a> {
    pub name: &'a str,
    pub comments: Vec<String>,
    pub fields: Vec<WrittenField<'a>>,
}

pub struct WrittenField<'a> {
    pub name: &'a str,
    pub number: u32,
    pub client_type: &'a str,
    pub oneof: Option<&'a str>,
    pub encoding: Option<WireEncoding>,
    pub packed: Option<bool>,
    pub wire_types: &'a [u8],
}

pub struct WrittenEnum<'a> {
    pub name: &'a str,
    pub comments: Vec<String>,
    pub values: Vec<(String, i64)>,
    /// Written as zero when no value is, since proto3 requires the first value to be zero.
    pub unspecified_value: String,
}

pub fn write_obfuscated_proto(report: &ProtocolReport) -> String {
    let type_names: HashMap<&str, &str> = report
        .messages
        .iter()
        .map(|message| message.name.as_str())
        .chain(report.enums.iter().map(|proto_enum| proto_enum.name.as_str()))
        .map(|name| (name, name))
        .collect();

    let mut proto = String::from(SYNTAX_LINE);
    proto.push_str("\n// The protocol classes of the client under their client names.\n");

    let mut messages: Vec<&MessageReport> = report.messages.iter().collect();
    messages.sort_by_key(|message| message.name.as_str());

    for message in messages {
        write_message(&mut proto, &client_message(message), &type_names);
    }

    let mut enums: Vec<&EnumReport> = report.enums.iter().collect();
    enums.sort_by_key(|proto_enum| proto_enum.name.as_str());

    for proto_enum in enums {
        write_enum(&mut proto, &client_enum(proto_enum));
    }

    proto
}

fn client_message(message: &MessageReport) -> WrittenMessage<'_> {
    let comments = command_comments(message.cmd_id, message.kind);

    WrittenMessage {
        name: &message.name,
        comments,
        fields: message.fields.iter().map(client_field).collect(),
    }
}

/// The command id, then the kind, each on its own line so readers that know only `CmdID:` still parse it.
pub fn command_comments(cmd_id: Option<u16>, kind: Option<CommandKind>) -> Vec<String> {
    let cmd_id = cmd_id.map(|cmd_id| format!("CmdID: {cmd_id}"));
    let kind = kind.map(|kind| format!("Kind: {}", kind.label()));

    cmd_id.into_iter().chain(kind).collect()
}

fn client_field(field: &FieldReport) -> WrittenField<'_> {
    WrittenField {
        name: &field.name,
        number: field.number,
        client_type: &field.client_type,
        oneof: field.oneof.as_deref(),
        encoding: field.encoding,
        packed: field.packed,
        wire_types: &[],
    }
}

/// Values take the enum name as their prefix, since proto3 puts the values of every enum in one scope.
fn client_enum(proto_enum: &EnumReport) -> WrittenEnum<'_> {
    let name = proto_enum.name.as_str();
    let values = proto_enum
        .values
        .iter()
        .map(|value| (format!("{name}_{}", value.client_name), value.number))
        .collect();

    WrittenEnum {
        name,
        comments: Vec::new(),
        values,
        unspecified_value: format!("{name}_UNSPECIFIED"),
    }
}

pub fn write_message(proto: &mut String, message: &WrittenMessage, type_names: &HashMap<&str, &str>) {
    proto.push('\n');
    write_comments(proto, &message.comments);
    let _ = writeln!(proto, "message {} {{", message.name);

    let mut written_oneofs = HashSet::new();

    for field in &message.fields {
        let Some(oneof) = field.oneof else {
            write_field(proto, "\t", field, type_names);
            continue;
        };

        if written_oneofs.insert(oneof) {
            write_oneof(proto, oneof, &message.fields, type_names);
        }
    }

    proto.push_str("}\n");
}

fn write_oneof(proto: &mut String, oneof: &str, fields: &[WrittenField], type_names: &HashMap<&str, &str>) {
    let _ = writeln!(proto, "\toneof {} {{", oneof_name(oneof));

    for member in fields.iter().filter(|field| field.oneof == Some(oneof)) {
        write_field(proto, "\t\t", member, type_names);
    }

    proto.push_str("\t}\n");
}

/// protoc names the case property of `oneof entity` `EntityCase`. An obfuscated property has lost that suffix and names
/// the oneof as it is.
fn oneof_name(case_property: &str) -> String {
    match case_property.strip_suffix(CASE_PROPERTY_SUFFIX) {
        Some(oneof) if !is_obfuscated_name(case_property) => snake_case(oneof),
        _ => case_property.to_owned(),
    }
}

fn write_field(proto: &mut String, indent: &str, field: &WrittenField, type_names: &HashMap<&str, &str>) {
    let options = if field.packed == Some(false) && is_packable(field) {
        " [packed = false]"
    } else {
        ""
    };
    let _ = writeln!(
        proto,
        "{indent}{} {} = {}{options};",
        field_type(field, type_names),
        field.name,
        field.number
    );
}

fn write_comments(proto: &mut String, comments: &[String]) {
    for comment in comments {
        let _ = writeln!(proto, "// {comment}");
    }
}

fn is_packable(field: &WrittenField) -> bool {
    matches!(ClientType::parse(field.client_type), ClientType::Repeated(_))
        && field.encoding != Some(WireEncoding::LengthDelimited)
}

fn field_type(field: &WrittenField, type_names: &HashMap<&str, &str>) -> String {
    let encoding = ValueEncoding {
        wire_types: field.wire_types,
        encoding: field.encoding,
    };

    match ClientType::parse(field.client_type) {
        ClientType::Single(type_name) => value_type(type_name, &encoding, type_names),
        ClientType::Repeated(element) => format!("repeated {}", value_type(element, &encoding, type_names)),
        ClientType::Map(key, value) => format!(
            "map<{}, {}>",
            value_type(key, &ValueEncoding::UNKNOWN, type_names),
            value_type(value, &ValueEncoding::UNKNOWN, type_names)
        ),
    }
}

struct ValueEncoding<'a> {
    wire_types: &'a [u8],
    encoding: Option<WireEncoding>,
}

impl ValueEncoding<'_> {
    const UNKNOWN: ValueEncoding<'static> = ValueEncoding {
        wire_types: &[],
        encoding: None,
    };

    fn is(&self, encoding: WireEncoding, wire_type: u8) -> bool {
        match self.encoding {
            Some(known) => known == encoding,
            None => self.wire_types.contains(&wire_type),
        }
    }

    fn is_zigzag(&self) -> bool {
        self.encoding == Some(WireEncoding::ZigZag)
    }
}

fn value_type(client_type: &str, encoding: &ValueEncoding, type_names: &HashMap<&str, &str>) -> String {
    let is_fixed32 = encoding.is(WireEncoding::Fixed32, FIXED32_WIRE_TYPE);
    let is_fixed64 = encoding.is(WireEncoding::Fixed64, FIXED64_WIRE_TYPE);
    let is_zigzag = encoding.is_zigzag();

    let scalar = match client_type {
        "uint" if is_fixed32 => "fixed32",
        "int" if is_fixed32 => "sfixed32",
        "ulong" if is_fixed64 => "fixed64",
        "long" if is_fixed64 => "sfixed64",
        "int" if is_zigzag => "sint32",
        "long" if is_zigzag => "sint64",
        "uint" => "uint32",
        "int" => "int32",
        "ulong" => "uint64",
        "long" => "int64",
        "bool" => "bool",
        "string" => "string",
        "float" => "float",
        "double" => "double",
        "ByteString" => "bytes",
        _ => "",
    };
    if !scalar.is_empty() {
        return scalar.to_owned();
    }

    let type_name = type_names.get(client_type::short_name(client_type));

    type_name.map_or("bytes", |name| name).to_owned()
}

pub fn write_enum(proto: &mut String, proto_enum: &WrittenEnum) {
    let has_zero = proto_enum.values.iter().any(|&(_, number)| number == 0);
    let mut seen_numbers = HashSet::new();
    let has_aliases = !proto_enum.values.iter().all(|&(_, number)| seen_numbers.insert(number));

    proto.push('\n');
    write_comments(proto, &proto_enum.comments);
    let _ = writeln!(proto, "enum {} {{", proto_enum.name);

    if has_aliases {
        proto.push_str("\toption allow_alias = true;\n");
    }

    if !has_zero {
        let _ = writeln!(proto, "\t{} = 0;", proto_enum.unspecified_value);
    }

    let mut values: Vec<&(String, i64)> = proto_enum.values.iter().collect();
    values.sort_by_key(|&&(_, number)| number != 0);

    for (name, number) in values {
        let _ = writeln!(proto, "\t{name} = {number};");
    }

    proto.push_str("}\n");
}
