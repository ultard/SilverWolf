use std::collections::HashMap;

use anyhow::{Context, Result, bail};

pub struct ProtoSchema {
    pub messages: Vec<ProtoMessage>,
    pub enums: Vec<ProtoEnum>,
}

pub struct ProtoEnum {
    pub name: String,
    pub client_name: Option<String>,
    pub values: Vec<ProtoEnumValue>,
}

pub struct ProtoEnumValue {
    pub name: String,
    pub number: i64,
}

pub struct ProtoMessage {
    pub name: String,
    pub client_name: Option<String>,
    pub cmd_id: Option<u16>,
    pub fields: Vec<ProtoField>,
}

#[derive(Default)]
struct BlockComments {
    client_name: Option<String>,
    cmd_id: Option<u16>,
}

pub struct ProtoField {
    pub name: String,
    pub number: u32,
    pub field_type: ProtoType,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum ProtoType {
    Single(String),
    Repeated(String),
    Map(String, String),
}

enum Block {
    Message(ProtoMessage),
    Oneof,
    Enum(ProtoEnum),
}

#[derive(Default)]
struct Parser {
    messages: Vec<ProtoMessage>,
    enums: Vec<ProtoEnum>,
    open: Vec<Block>,
    comments: BlockComments,
}

impl ProtoSchema {
    pub fn parse(text: &str) -> Result<Self> {
        let mut parser = Parser::default();

        for (line_index, raw_line) in text.lines().enumerate() {
            parser
                .parse_line(raw_line)
                .with_context(|| format!("line {}: {raw_line}", line_index + 1))?;
        }

        if !parser.open.is_empty() {
            bail!("the file ends inside a block");
        }

        Ok(Self {
            messages: parser.messages,
            enums: parser.enums,
        })
    }

    pub fn message_index_by_name(&self) -> HashMap<&str, usize> {
        self.messages
            .iter()
            .enumerate()
            .map(|(index, message)| (message.name.as_str(), index))
            .collect()
    }
}

impl Parser {
    fn parse_line(&mut self, raw_line: &str) -> Result<()> {
        let trimmed = raw_line.trim();
        self.comments.read(trimmed)?;

        let line = trimmed.split("//").next().unwrap_or_default().trim();
        if line.is_empty() {
            return Ok(());
        }

        if line == "}" {
            return self.close_block();
        }

        if let Some(block) = self.opened_block(line) {
            self.open.push(block);
            return Ok(());
        }

        self.comments = BlockComments::default();
        let first_word = line.split_whitespace().next().unwrap_or_default();
        let is_option = ["option", "reserved", "extensions"].contains(&first_word);

        match self.open.last_mut() {
            None => parse_top_level(line),
            Some(_) if is_option => Ok(()),
            Some(Block::Enum(proto_enum)) => parse_enum_value(line, proto_enum),
            Some(Block::Message(_) | Block::Oneof) => {
                let field = parse_field(line)?;
                self.innermost_message()?.fields.push(field);

                Ok(())
            }
        }
    }

    fn opened_block(&mut self, line: &str) -> Option<Block> {
        if let Some(name) = block_name(line, "message") {
            let comments = std::mem::take(&mut self.comments);

            return Some(Block::Message(ProtoMessage {
                name,
                client_name: comments.client_name,
                cmd_id: comments.cmd_id,
                fields: Vec::new(),
            }));
        }

        if let Some(name) = block_name(line, "enum") {
            let comments = std::mem::take(&mut self.comments);

            return Some(Block::Enum(ProtoEnum {
                name,
                client_name: comments.client_name,
                values: Vec::new(),
            }));
        }

        block_name(line, "oneof").map(|_| Block::Oneof)
    }

    fn close_block(&mut self) -> Result<()> {
        match self.open.pop().context("'}' closes no block")? {
            Block::Message(message) => self.messages.push(message),
            Block::Enum(proto_enum) => self.enums.push(proto_enum),
            Block::Oneof => {}
        }

        Ok(())
    }

    fn innermost_message(&mut self) -> Result<&mut ProtoMessage> {
        self.open
            .iter_mut()
            .rev()
            .find_map(|block| match block {
                Block::Message(message) => Some(message),
                Block::Oneof | Block::Enum(_) => None,
            })
            .context("a field outside a message")
    }
}

fn parse_top_level(line: &str) -> Result<()> {
    let is_file_option = ["syntax", "option", "package", "import"]
        .iter()
        .any(|word| line.starts_with(word));

    if is_file_option {
        return Ok(());
    }

    bail!("expected a message or an enum")
}

fn parse_enum_value(line: &str, proto_enum: &mut ProtoEnum) -> Result<()> {
    let declaration = line.strip_suffix(';').context("an enum value must end with ';'")?;
    let (name, number) = declaration
        .split_once('=')
        .context("an enum value must have '= number'")?;
    let number = number.split('[').next().unwrap_or_default().trim();

    proto_enum.values.push(ProtoEnumValue {
        name: name.trim().to_owned(),
        number: number.parse().context("the enum value is not an integer")?,
    });

    Ok(())
}

impl BlockComments {
    fn read(&mut self, line: &str) -> Result<()> {
        if let Some(client_name) = line.strip_prefix("// Obf:") {
            self.client_name = Some(client_name.trim().to_owned());
        }

        if let Some(cmd_id) = line.strip_prefix("// CmdID:") {
            self.cmd_id = Some(
                cmd_id
                    .trim()
                    .parse()
                    .context("the command id is not a 16-bit integer")?,
            );
        }

        Ok(())
    }
}

fn block_name(line: &str, keyword: &str) -> Option<String> {
    let rest = line.strip_prefix(keyword)?.strip_prefix(' ')?;
    let name = rest.strip_suffix('{')?.trim();

    Some(name.to_owned())
}

fn parse_field(line: &str) -> Result<ProtoField> {
    let declaration = line.strip_suffix(';').context("a field must end with ';'")?;
    let (left, number_text) = declaration.split_once('=').context("a field must have '= number'")?;
    let number = number_text
        .split('[')
        .next()
        .unwrap_or_default()
        .trim()
        .parse()
        .context("the field number is not an integer")?;
    let (type_text, name) = left
        .trim()
        .rsplit_once(' ')
        .context("a field must have a type and a name")?;
    let field_type = parse_field_type(type_text.trim())?;

    Ok(ProtoField {
        name: name.to_owned(),
        number,
        field_type,
    })
}

fn parse_field_type(text: &str) -> Result<ProtoType> {
    let text = text.strip_prefix("optional ").unwrap_or(text);

    if let Some(element) = text.strip_prefix("repeated ") {
        return Ok(ProtoType::Repeated(element.trim().to_owned()));
    }

    if let Some(arguments) = text.strip_prefix("map<").and_then(|rest| rest.strip_suffix('>')) {
        let (key, value) = arguments
            .split_once(',')
            .context("a map needs a key and a value type")?;

        return Ok(ProtoType::Map(key.trim().to_owned(), value.trim().to_owned()));
    }

    if text.contains(' ') {
        bail!("unsupported field label in '{text}'");
    }

    Ok(ProtoType::Single(text.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::{ProtoSchema, ProtoType};

    #[test]
    fn nested_types_oneofs_and_dumper_comments_parse() {
        let schema = ProtoSchema::parse(
            "syntax = \"proto3\"; // dumper | Game Version: 4.4.0\n\
             // Obf: CLLBJDEJFNF\n\
             // WriteTo: 0x1BD789D0 | MergeFrom: 0x1BD78CE0\n\
             message SlotInfo {\n\
             \tmessage OOIDNDCPEAF {\n\
             \t\tenum DAHCIBCIIAD {\n\
             \t\t\tDAHCIBCIIAD_MNEIHEIGLPO = 0;\n\
             \t\t}\n\
             \t}\n\
             \tuint32 id = 2; // offset: 32\n\
             \toneof body {\n\
             \t\tOOIDNDCPEAF inner = 101;\n\
             \t}\n\
             \treserved 3;\n\
             \toptional uint32 slot = 14;\n\
             \trepeated uint32 values = 15 [packed = true];\n\
             }\n",
        )
        .unwrap();

        let slot_info = schema
            .messages
            .iter()
            .find(|message| message.name == "SlotInfo")
            .unwrap();
        let numbers: Vec<u32> = slot_info.fields.iter().map(|field| field.number).collect();

        assert_eq!(slot_info.client_name.as_deref(), Some("CLLBJDEJFNF"));
        assert_eq!(numbers, [2, 101, 14, 15]);
        assert_eq!(slot_info.fields[2].field_type, ProtoType::Single("uint32".to_owned()));
        assert!(schema.messages.iter().any(|message| message.name == "OOIDNDCPEAF"));
        assert_eq!(schema.enums[0].name, "DAHCIBCIIAD");
        assert!(
            schema
                .messages
                .iter()
                .all(|message| message.name != "OOIDNDCPEAF" || message.client_name.is_none())
        );
    }
}
