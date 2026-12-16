use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, bail};
use iced_x86::{Mnemonic, OpKind, Register};

use metadata::Metadata;
use metadata::code::instructions_at;
use metadata::model::{Constant, Field, Property, TypeDefinition, TypeId};
use metadata::write::csharp::CSharpNames;

use crate::client_type;

use super::encodings::FieldEncoding;

const CONSTRUCTOR_NAME: &str = ".ctor";
const STATIC_CONSTRUCTOR_NAME: &str = ".cctor";
const WRITE_TO_NAME: &str = "WriteTo";
const MESSAGE_DESCRIPTOR_TYPE: &str = "MessageDescriptor";

pub struct ClientProtocol {
    pub messages: Vec<ClientMessage>,
    pub enums: Vec<ClientEnum>,
    pub skipped_messages: Vec<String>,
    message_index_by_name: HashMap<String, usize>,
    message_index_by_class: HashMap<TypeId, usize>,
}

pub struct ClientEnum {
    pub name: String,
    pub values: Vec<(String, i64)>,
}

pub struct ClientMessage {
    pub name: String,
    pub fields: Vec<ClientField>,
    pub constructor_rvas: Vec<u32>,
    pub write_to_rva: Option<u32>,
    pub static_constructor_rva: Option<u32>,
}

pub struct ClientField {
    pub number: u32,
    pub property_name: String,
    pub type_name: String,
    pub getter_rva: Option<u32>,
    pub setter_rva: Option<u32>,
    pub offset: Option<u32>,
    pub message_index: Option<usize>,
    pub oneof: Option<String>,
    pub encoding: Option<FieldEncoding>,
}

struct ClassProperty {
    name: String,
    type_name: String,
    is_static: bool,
    getter_rva: Option<u32>,
    setter_rva: Option<u32>,
}

/// The field numbers of each oneof case enum, by the full name of the enum: `Message.Case`. Protoc nests one in the
/// message per oneof, with `None` at zero and a value per member at the member's field number.
type OneofCases = HashMap<String, HashSet<u32>>;

impl ClientProtocol {
    pub fn load(metadata: &Metadata, names: &CSharpNames, assembly_name: &str) -> Result<Self> {
        let image = metadata
            .images()
            .iter()
            .find(|image| image.name == assembly_name)
            .with_context(|| format!("the client has no assembly named {assembly_name}"))?;

        let mut messages = Vec::new();
        let mut message_index_by_class = HashMap::new();
        let mut enums = Vec::new();
        let mut skipped_messages = Vec::new();
        let oneof_cases = oneof_cases(metadata, image.type_ids());

        for class in image.type_ids() {
            let definition = metadata.type_definition(class);

            if definition.is_enum {
                enums.extend(load_enum(definition));
                continue;
            }

            if !is_message_class(names, definition) {
                continue;
            }

            match load_message(metadata, names, definition, &oneof_cases) {
                Ok(message) => {
                    message_index_by_class.insert(class, messages.len());
                    messages.push(message);
                }
                Err(error) => skipped_messages.push(format!("{error:#}")),
            }
        }

        if messages.is_empty() {
            bail!("{assembly_name} has no protobuf message classes");
        }

        let message_index_by_name = messages
            .iter()
            .enumerate()
            .map(|(index, message)| (message.name.clone(), index))
            .collect();

        let mut protocol = Self {
            messages,
            enums,
            skipped_messages,
            message_index_by_name,
            message_index_by_class,
        };
        protocol.link_message_fields();

        Ok(protocol)
    }

    pub fn message_index(&self, type_name: &str) -> Option<usize> {
        self.message_index_by_name
            .get(client_type::short_name(type_name))
            .copied()
    }

    pub fn message_of_class(&self, class: TypeId) -> Option<usize> {
        self.message_index_by_class.get(&class).copied()
    }

    fn link_message_fields(&mut self) {
        let links: Vec<Vec<Option<usize>>> = self
            .messages
            .iter()
            .map(|message| {
                message
                    .fields
                    .iter()
                    .map(|field| self.message_index(&field.type_name))
                    .collect()
            })
            .collect();

        for (message, field_messages) in self.messages.iter_mut().zip(links) {
            for (field, message_index) in message.fields.iter_mut().zip(field_messages) {
                field.message_index = message_index;
            }
        }
    }
}

fn load_enum(definition: &TypeDefinition) -> Option<ClientEnum> {
    if definition.declaring_type.is_some() {
        return None;
    }

    let values = definition
        .fields
        .iter()
        .filter_map(|field| Some((field.name.clone(), literal_value(field)?)))
        .collect();

    Some(ClientEnum {
        name: definition.name.clone(),
        values,
    })
}

fn literal_value(field: &Field) -> Option<i64> {
    if !field.attributes.is_literal() {
        return None;
    }

    match field.constant {
        Some(Constant::Integer(value)) => i64::try_from(value).ok(),
        _ => None,
    }
}

fn oneof_cases(metadata: &Metadata, classes: impl Iterator<Item = TypeId>) -> OneofCases {
    let mut cases = OneofCases::new();

    for class in classes {
        let definition = metadata.type_definition(class);
        let Some(declaring_type) = definition.declaring_type.filter(|_| definition.is_enum) else {
            continue;
        };
        let numbers = definition
            .fields
            .iter()
            .filter_map(literal_value)
            .filter(|&number| number != 0)
            .filter_map(|number| u32::try_from(number).ok())
            .collect();
        let declaring_name = &metadata.type_definition(declaring_type).name;

        cases.insert(format!("{declaring_name}.{}", definition.name), numbers);
    }

    cases
}

fn is_message_class(names: &CSharpNames, definition: &TypeDefinition) -> bool {
    let own_interface = format!("IMessage<{}>", definition.name);

    definition
        .interfaces
        .iter()
        .any(|&interface| names.of(interface) == own_interface)
}

fn load_message(
    metadata: &Metadata,
    names: &CSharpNames,
    definition: &TypeDefinition,
    oneof_cases: &OneofCases,
) -> Result<ClientMessage> {
    let field_numbers: Vec<u32> = definition
        .fields
        .iter()
        .filter(|field| names.of(field.type_ref) == "int")
        .filter_map(literal_value)
        .filter_map(|number| u32::try_from(number).ok())
        .collect();

    // protoc emits a FieldNumber constant and a property per field in the same order. A oneof adds a read-only case
    // property typed with an enum nested in the message; nested field types live one level deeper and have setters.
    let nested_prefix = format!("{}.", definition.name);
    let (field_properties, case_properties): (Vec<ClassProperty>, Vec<ClassProperty>) = definition
        .properties
        .iter()
        .map(|property| class_property(metadata, names, property))
        .filter(|property| !property.is_static && property.type_name != MESSAGE_DESCRIPTOR_TYPE)
        .partition(|property| property.setter_rva.is_some() || !property.type_name.starts_with(&nested_prefix));
    let oneof_of = |number: u32| {
        case_properties
            .iter()
            .find(|property| {
                oneof_cases
                    .get(&property.type_name)
                    .is_some_and(|numbers| numbers.contains(&number))
            })
            .map(|property| property.name.clone())
    };

    if field_numbers.len() != field_properties.len() {
        bail!(
            "{} has {} field numbers but {} field properties",
            definition.name,
            field_numbers.len(),
            field_properties.len()
        );
    }

    let image = metadata.game_assembly();
    let fields = field_numbers
        .into_iter()
        .zip(field_properties)
        .map(|(number, property)| ClientField {
            number,
            offset: property.getter_rva.and_then(|rva| plain_load_offset(&image, rva)),
            message_index: None,
            oneof: oneof_of(number),
            property_name: property.name,
            type_name: property.type_name,
            getter_rva: property.getter_rva,
            setter_rva: property.setter_rva,
            encoding: None,
        })
        .collect();

    let methods: Vec<(&str, u32)> = metadata
        .methods_of(definition)
        .filter_map(|(_, method)| Some((method.name.as_str(), compiled_rva(method.rva)?)))
        .collect();
    let first_named = |name: &str| methods.iter().find(|(method, _)| *method == name).map(|&(_, rva)| rva);

    Ok(ClientMessage {
        name: definition.name.clone(),
        fields,
        constructor_rvas: methods
            .iter()
            .filter(|(method, _)| *method == CONSTRUCTOR_NAME)
            .map(|&(_, rva)| rva)
            .collect(),
        write_to_rva: first_named(WRITE_TO_NAME),
        static_constructor_rva: first_named(STATIC_CONSTRUCTOR_NAME),
    })
}

fn class_property(metadata: &Metadata, names: &CSharpNames, property: &Property) -> ClassProperty {
    let getter = property.getter.map(|getter| metadata.method(getter));
    let setter = property.setter.map(|setter| metadata.method(setter));
    let type_name = getter.map_or("", |getter| names.of(getter.return_type));

    ClassProperty {
        name: property.name.clone(),
        type_name: type_name.to_owned(),
        is_static: getter.is_some_and(|getter| getter.attributes.is_static()),
        getter_rva: getter.and_then(|getter| compiled_rva(getter.rva)),
        setter_rva: setter.and_then(|setter| compiled_rva(setter.rva)),
    }
}

pub fn compiled_rva(rva: u64) -> Option<u32> {
    if rva == 0 {
        return None;
    }

    u32::try_from(rva).ok()
}

fn plain_load_offset(image: &pe::Image<'_>, getter_rva: u32) -> Option<u32> {
    let [load, next] = instructions_at(image, getter_rva, 2).try_into().ok()?;

    let is_load = matches!(
        load.mnemonic(),
        Mnemonic::Mov | Mnemonic::Movzx | Mnemonic::Movsx | Mnemonic::Movsxd | Mnemonic::Movss | Mnemonic::Movsd
    );
    let reads_this = load.op_count() == 2
        && load.op1_kind() == OpKind::Memory
        && load.memory_base() == Register::RCX
        && load.memory_index() == Register::None;

    if !is_load || !reads_this || next.mnemonic() != Mnemonic::Ret {
        return None;
    }

    u32::try_from(load.memory_displacement64()).ok()
}
