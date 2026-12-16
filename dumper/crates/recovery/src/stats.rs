use anyhow::Result;

use protocol::{ProtoSchema, ProtoType, is_obfuscated_name};

const ONEOF_KEYWORD: &str = "oneof ";
const ZIGZAG_TYPES: [&str; 2] = ["sint32", "sint64"];
const FIXED_TYPES: [&str; 4] = ["fixed32", "fixed64", "sfixed32", "sfixed64"];

#[derive(Default, PartialEq, Eq, Debug)]
pub struct SchemaStats {
    pub messages: usize,
    pub obfuscated_messages: usize,
    pub commands: usize,
    pub obfuscated_commands: usize,
    pub fields: usize,
    pub obfuscated_fields: usize,
    pub enums: usize,
    pub obfuscated_enums: usize,
    pub enum_values: usize,
    pub obfuscated_enum_values: usize,
    pub oneofs: usize,
    pub zigzag_fields: usize,
    pub fixed_fields: usize,
}

impl SchemaStats {
    pub fn of(proto: &str) -> Result<Self> {
        let schema = ProtoSchema::parse(proto)?;
        let mut stats = Self {
            oneofs: proto
                .lines()
                .filter(|line| line.trim_start().starts_with(ONEOF_KEYWORD))
                .count(),
            ..Self::default()
        };

        for message in &schema.messages {
            let is_obfuscated = is_obfuscated_name(&message.name);
            stats.messages += 1;
            stats.obfuscated_messages += usize::from(is_obfuscated);

            if message.cmd_id.is_some() {
                stats.commands += 1;
                stats.obfuscated_commands += usize::from(is_obfuscated);
            }

            for field in &message.fields {
                let element = match &field.field_type {
                    ProtoType::Single(element) | ProtoType::Repeated(element) => element.as_str(),
                    ProtoType::Map(..) => "",
                };
                stats.fields += 1;
                stats.obfuscated_fields += usize::from(is_obfuscated_name(&field.name));
                stats.zigzag_fields += usize::from(ZIGZAG_TYPES.contains(&element));
                stats.fixed_fields += usize::from(FIXED_TYPES.contains(&element));
            }
        }

        for proto_enum in &schema.enums {
            stats.enums += 1;
            stats.obfuscated_enums += usize::from(is_obfuscated_name(&proto_enum.name));

            for value in &proto_enum.values {
                let last_word = value.name.rsplit('_').next().unwrap_or(&value.name);
                stats.enum_values += 1;
                stats.obfuscated_enum_values += usize::from(is_obfuscated_name(last_word));
            }
        }

        Ok(stats)
    }

    pub fn obfuscated_summary(&self) -> String {
        format!(
            "still obfuscated: {} of {} messages ({} of {} commands), {} of {} fields, {} of {} enums, {} of {} enum \
             values; {} oneofs, {} zigzag and {} fixed fields",
            self.obfuscated_messages,
            self.messages,
            self.obfuscated_commands,
            self.commands,
            self.obfuscated_fields,
            self.fields,
            self.obfuscated_enums,
            self.enums,
            self.obfuscated_enum_values,
            self.enum_values,
            self.oneofs,
            self.zigzag_fields,
            self.fixed_fields
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_obfuscated_names_and_encodings() {
        let proto = "syntax = \"proto3\";\n\
                     // CmdID: 5\n\
                     message ABCDEFGHIJK {\n\
                     \tsint32 hp = 1;\n\
                     \toneof KLMNOPQRSTU {\n\
                     \t\tuint32 LMNOPQRSTUV = 2;\n\
                     \t}\n\
                     }\n\
                     enum AvatarType {\n\
                     \tAVATAR_TYPE_NLCDGIPGFDJ = 0;\n\
                     \tAVATAR_TYPE_NONE = 1;\n\
                     }\n";
        let stats = SchemaStats::of(proto).unwrap();

        assert_eq!(
            stats,
            SchemaStats {
                messages: 1,
                obfuscated_messages: 1,
                commands: 1,
                obfuscated_commands: 1,
                fields: 2,
                obfuscated_fields: 1,
                enums: 1,
                obfuscated_enums: 0,
                enum_values: 2,
                obfuscated_enum_values: 1,
                oneofs: 1,
                zigzag_fields: 1,
                fixed_fields: 0,
            }
        );
    }
}
