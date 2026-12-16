use std::collections::HashMap;

use serde::Serialize;

use metadata::write::script::ScriptName;
use protocol::naming::pascal_case;
use protocol::report::ProtocolReport;

use crate::proto_writer::RecoveredNames;

const GETTER_PREFIX: &str = "get_";
const SETTER_PREFIX: &str = "set_";
const METHOD_SEPARATOR: &str = "$$";

#[derive(Serialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "PascalCase")]
pub struct IdaName {
    pub address: u64,
    pub name: String,
    pub comment: String,
}

pub fn ida_names(script_names: &[ScriptName], recovered: &RecoveredNames, report: &ProtocolReport) -> Vec<IdaName> {
    let type_renames = TypeRenames::new(recovered);
    let mut names: HashMap<u64, IdaName> = HashMap::new();

    for script_name in script_names {
        let renamed = type_renames.rename(&script_name.name);

        if renamed != script_name.name {
            names.insert(
                script_name.address,
                IdaName {
                    address: script_name.address,
                    name: renamed,
                    comment: script_name.name.clone(),
                },
            );
        }
    }

    for (address, name) in accessor_names(recovered, report) {
        names.insert(address, name);
    }

    let mut names: Vec<IdaName> = names.into_values().collect();
    names.sort_by_key(|name| name.address);

    names
}

struct TypeRenames<'a> {
    by_client_name: HashMap<&'a str, &'a str>,
}

impl<'a> TypeRenames<'a> {
    fn new(recovered: &'a RecoveredNames) -> Self {
        let messages = recovered
            .messages
            .iter()
            .map(|(client_name, message)| (client_name.as_str(), message.name.as_str()));
        let enums = recovered
            .enums
            .iter()
            .map(|(client_name, name)| (client_name.as_str(), name.as_str()));
        let by_client_name = messages
            .chain(enums)
            .filter(|(client_name, name)| client_name != name)
            .collect();

        Self { by_client_name }
    }

    fn rename(&self, name: &str) -> String {
        match name.split_once(METHOD_SEPARATOR) {
            Some((type_name, method)) => format!("{}{METHOD_SEPARATOR}{method}", self.rename_words(type_name)),
            None => self.rename_words(name),
        }
    }

    fn rename_words(&self, text: &str) -> String {
        let mut renamed = String::with_capacity(text.len());
        let mut rest = text;

        while !rest.is_empty() {
            let word_length = rest
                .find(|character: char| !character.is_ascii_alphanumeric())
                .unwrap_or(rest.len());
            let (word, after_word) = rest.split_at(word_length);
            renamed.push_str(self.by_client_name.get(word).copied().unwrap_or(word));

            let separator_length = after_word
                .find(|character: char| character.is_ascii_alphanumeric())
                .unwrap_or(after_word.len());
            let (separator, after_separator) = after_word.split_at(separator_length);
            renamed.push_str(separator);
            rest = after_separator;
        }

        renamed
    }
}

fn accessor_names(recovered: &RecoveredNames, report: &ProtocolReport) -> Vec<(u64, IdaName)> {
    let mut names = Vec::new();

    for message in &report.messages {
        let Some(recovered_message) = recovered.messages.get(&message.name) else {
            continue;
        };

        for field in &message.fields {
            let field_name = recovered_message
                .fields
                .get(&field.number)
                .map_or(field.name.as_str(), String::as_str);
            let property = pascal_case(field_name);
            let accessors = [(&field.getter, GETTER_PREFIX), (&field.setter, SETTER_PREFIX)];

            for (rva, prefix) in accessors {
                let Some(address) = rva.as_deref().and_then(parse_hex) else {
                    continue;
                };
                let name = IdaName {
                    address,
                    name: format!("{}{METHOD_SEPARATOR}{prefix}{property}", recovered_message.name),
                    comment: format!("{}.{prefix}{} = {}", message.name, field.name, field.number),
                };
                names.push((address, name));
            }
        }
    }

    names
}

fn parse_hex(text: &str) -> Option<u64> {
    u64::from_str_radix(text.strip_prefix("0x")?, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto_writer::RecoveredMessage;
    use protocol::report::{EnumReport, FieldReport, MessageReport};

    fn report() -> ProtocolReport {
        let field = FieldReport {
            number: 3,
            name: "ABCDEFGHIJK".to_owned(),
            client_type: "uint".to_owned(),
            oneof: None,
            encoding: None,
            packed: None,
            offset: Some("0x18".to_owned()),
            getter: Some("0x1000".to_owned()),
            setter: Some("0x1010".to_owned()),
            reads: Vec::new(),
            writes: Vec::new(),
            value_flows: Vec::new(),
        };
        let message = MessageReport {
            name: "KLMNOPQRSTU".to_owned(),
            cmd_id: None,
            kind: None,
            fields: vec![field],
            received_by: Vec::new(),
            constructed_by: Vec::new(),
            class_referenced_by: Vec::new(),
        };
        let proto_enum = EnumReport {
            name: "VWXYZABCDEF".to_owned(),
            values: Vec::new(),
        };

        ProtocolReport {
            messages: vec![message],
            enums: vec![proto_enum],
        }
    }

    fn recovered() -> RecoveredNames {
        let message = RecoveredMessage {
            name: "GetBagScRsp".to_owned(),
            fields: HashMap::from([(3, "item_count".to_owned())]),
        };

        RecoveredNames {
            messages: HashMap::from([("KLMNOPQRSTU".to_owned(), message)]),
            enums: HashMap::from([("VWXYZABCDEF".to_owned(), "ItemType".to_owned())]),
        }
    }

    fn script_name(address: u64, name: &str) -> ScriptName {
        ScriptName {
            address,
            name: name.to_owned(),
        }
    }

    #[test]
    fn accessors_are_named_after_the_recovered_field() {
        let script = [script_name(0x1000, "KLMNOPQRSTU$$QQQQQQQQQQQ")];
        let names = ida_names(&script, &recovered(), &report());

        assert_eq!(names[0].name, "GetBagScRsp$$get_ItemCount");
        assert_eq!(names[0].comment, "KLMNOPQRSTU.get_ABCDEFGHIJK = 3");
        assert_eq!(names[1].name, "GetBagScRsp$$set_ItemCount");
    }

    #[test]
    fn classes_are_renamed_inside_generic_and_nested_names() {
        let script = [
            script_name(1, "Google.Protobuf.MessageParser<KLMNOPQRSTU>_TypeInfo"),
            script_name(2, "KLMNOPQRSTU.<>c$$<.cctor>b__23_0"),
            script_name(3, "System.Action<VWXYZABCDEF>$$Invoke"),
        ];
        let names: Vec<String> = ida_names(&script, &recovered(), &report())
            .into_iter()
            .map(|name| name.name)
            .collect();

        assert_eq!(names[0], "Google.Protobuf.MessageParser<GetBagScRsp>_TypeInfo");
        assert_eq!(names[1], "GetBagScRsp.<>c$$<.cctor>b__23_0");
        assert_eq!(names[2], "System.Action<ItemType>$$Invoke");
    }

    #[test]
    fn method_names_and_unchanged_names_are_left_alone() {
        let script = [
            script_name(1, "PlayerModule$$KLMNOPQRSTU"),
            script_name(2, "PlayerModule$$Update"),
        ];

        let names = ida_names(&script, &recovered(), &report());

        assert!(names.iter().all(|name| name.address >= 0x1000));
    }
}
