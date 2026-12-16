use std::{
    collections::BTreeMap,
    io::{self, Write},
};

use rayon::prelude::*;

use super::csharp::{self, CSharpNames, with_space};
use crate::{
    model::{Event, Field, Metadata, Method, Property, TypeDefinition, TypeId, TypeRefId},
    query::GenericInstantiations,
};

const FIELD_TOKEN: u32 = 0x0400_0000;
const PROPERTY_TOKEN: u32 = 0x1700_0000;
const EVENT_TOKEN: u32 = 0x1400_0000;

pub fn write(metadata: &Metadata, output: &mut dyn Write) -> io::Result<()> {
    for (index, image) in metadata.images().iter().enumerate() {
        writeln!(output, "// Assembly {index}: {}", image.name)?;
    }

    writeln!(output)?;

    let writer = TypeWriter::new(metadata);
    let blocks: Vec<String> = metadata
        .type_ids_by_image()
        .par_iter()
        .map(|&type_id| writer.type_block(type_id))
        .collect();

    for block in blocks {
        output.write_all(block.as_bytes())?;
    }

    Ok(())
}

pub struct TypeWriter<'a> {
    metadata: &'a Metadata,
    names: CSharpNames,
    instantiations: GenericInstantiations,
}

impl<'a> TypeWriter<'a> {
    pub fn new(metadata: &'a Metadata) -> Self {
        Self {
            metadata,
            names: CSharpNames::new(metadata),
            instantiations: GenericInstantiations::new(metadata),
        }
    }

    pub fn type_block(&self, type_id: TypeId) -> String {
        let metadata = self.metadata;
        let definition = metadata.type_definition(type_id);
        let image_index = definition.image.index();
        let image = metadata.image(definition.image);
        let mut block = format!(
            "// AssemblyIndex: {} TypeIndexInAssembly: {}\n// TypeDefIndex: {}\n// Module: {}\n// Namespace: {}\n\
             // FullName: {}\n",
            image_index + 1,
            image.position_of(type_id).unwrap_or_default(),
            type_id.0,
            image.name,
            definition.namespace,
            metadata.display_full_name(type_id),
        );

        block.push_str(&self.declaration(type_id, definition));
        block.push_str("\n{\n");
        self.write_members(definition, &mut block);
        block.push_str("}\n\n");

        block
    }

    fn declaration(&self, type_id: TypeId, definition: &TypeDefinition) -> String {
        let metadata = self.metadata;
        let explicit_parent = definition
            .parent
            .filter(|&parent| !is_implicit_base(metadata, definition, parent))
            .map(|parent| self.names.of(parent));
        let bases: Vec<&str> = explicit_parent
            .into_iter()
            .chain(definition.interfaces.iter().map(|&interface| self.names.of(interface)))
            .collect();
        let mut declaration = format!(
            "{} {}",
            csharp::type_modifiers(definition),
            metadata.declaration_name(type_id),
        );

        if !bases.is_empty() {
            declaration.push_str(" : ");
            declaration.push_str(&bases.join(", "));
        }

        declaration
    }

    fn write_members(&self, definition: &TypeDefinition, block: &mut String) {
        if !definition.fields.is_empty() {
            block.push_str("\t// Fields\n");
        }

        for (position, field) in definition.fields.iter().enumerate() {
            let token = FIELD_TOKEN | (definition.first_field + position as u32);

            block.push_str(&format!("\t{}\n", self.field(field, token)));
        }

        if !definition.properties.is_empty() {
            block.push_str("\n\t// Properties\n");
        }

        for (position, property) in definition.properties.iter().enumerate() {
            let token = PROPERTY_TOKEN | (definition.first_property + position as u32);

            block.push_str(&format!("\t{}\n", self.property(property, token)));
        }

        if !definition.events.is_empty() {
            block.push_str("\n\t// Events\n");
        }

        for (position, event) in definition.events.iter().enumerate() {
            let token = EVENT_TOKEN | (definition.first_event + position as u32);

            block.push_str(&format!("\t{}\n", self.event(event, token)));
        }

        self.write_methods(definition, block);
    }

    fn field(&self, field: &Field, token: u32) -> String {
        let is_literal = field.attributes.is_literal();
        let value = match (&field.constant, is_literal) {
            (Some(constant), true) => format!(" = {}", csharp::constant(constant)),
            (None, true) => " = 0".to_owned(),
            (_, false) => String::new(),
        };
        let offset = if field.offset > 0 {
            format!("Offset: 0x{:X} ", field.offset)
        } else {
            String::new()
        };

        format!(
            "{}{} {}{value}; // {offset}Token: 0x{token:X}",
            with_space(csharp::field_modifiers(field.attributes)),
            self.names.of(field.type_ref),
            field.name,
        )
    }

    fn property(&self, property: &Property, token: u32) -> String {
        let metadata = self.metadata;
        let getter = property.getter.map(|getter| metadata.method(getter));
        let setter = property.setter.map(|setter| metadata.method(setter));
        let (type_name, attributes) = match (getter, setter) {
            (Some(getter), _) => (self.names.of(getter.return_type), getter.attributes),
            (None, Some(setter)) => {
                let value = setter
                    .parameters
                    .last()
                    .map(|parameter| self.names.of(parameter.type_ref));

                (value.unwrap_or("System.Void"), setter.attributes)
            }
            (None, None) => ("System.Void", Default::default()),
        };
        let mut accessors = String::new();

        if property.has_getter {
            accessors.push_str(&format!("/* 0x{:X} */ get; ", getter.map_or(0, |getter| getter.rva)));
        }

        if property.has_setter {
            accessors.push_str(&format!("/* 0x{:X} */ set; ", setter.map_or(0, |setter| setter.rva)));
        }

        format!(
            "{}{type_name} {} {{ {accessors}}} // Token: 0x{token:X}",
            with_space(csharp::method_modifiers(attributes)),
            property.name,
        )
    }

    fn event(&self, event: &Event, token: u32) -> String {
        let metadata = self.metadata;
        let accessors = [(event.add, "add"), (event.remove, "remove"), (event.raise, "raise")];
        let attributes = accessors
            .iter()
            .find_map(|(accessor, _)| accessor.map(|method| metadata.method(method).attributes))
            .unwrap_or_default();
        let type_name = event.type_ref.map_or("object", |type_ref| self.names.of(type_ref));
        let accessor_text: String = accessors
            .iter()
            .filter_map(|(accessor, name)| {
                let rva = metadata.method((*accessor)?).rva;

                Some(format!("/* 0x{rva:X} */ {name}; "))
            })
            .collect();

        format!(
            "{}event {type_name} {} {{ {accessor_text}}} // Token: 0x{token:X}",
            with_space(csharp::method_modifiers(attributes)),
            event.name,
        )
    }

    fn write_methods(&self, definition: &TypeDefinition, block: &mut String) {
        let is_interface = definition.is_interface();
        let (constructors, methods): (Vec<_>, Vec<_>) = self
            .metadata
            .methods_of(definition)
            .partition(|(_, method)| method.is_constructor());

        for (title, group) in [("Constructors", constructors), ("Methods", methods)] {
            if group.is_empty() {
                continue;
            }

            block.push_str(&format!("\n\t// {title}\n"));

            for (method_id, method) in group {
                block.push_str(&format!("\t{}\n", self.method(method, is_interface)));
                write_instantiations(self.instantiations.of(method_id), block);
            }
        }
    }

    fn method(&self, method: &Method, is_interface: bool) -> String {
        let metadata = self.metadata;
        let modifiers = if is_interface {
            String::new()
        } else {
            with_space(csharp::method_modifiers(method.attributes))
        };
        let parameters: Vec<&str> = method
            .parameters
            .iter()
            .map(|parameter| self.names.of(parameter.type_ref))
            .collect();
        let mut line = format!(
            "{modifiers}{} {}({}) {{}} // VA: 0x{:X} RVA: 0x{:X}",
            self.names.of(method.return_type),
            method.name,
            parameters.join(", "),
            metadata.image_base() + method.rva,
            method.rva,
        );
        let wrapper_name = metadata.wrapper_name(method.rva).filter(|_| method.name.is_empty());

        if let Some(wrapper_name) = wrapper_name {
            line.push_str(&format!(" Lua: {}", wrapper_name.qualified_name()));
        }

        line
    }
}

fn is_implicit_base(metadata: &Metadata, definition: &TypeDefinition, parent: TypeRefId) -> bool {
    let Some(parent_definition) = metadata.type_ref(parent).and_then(|type_ref| type_ref.definition()) else {
        return false;
    };
    let full_name = metadata.full_name(parent_definition);

    if definition.is_enum {
        return full_name == "System.Enum";
    }

    if definition.is_value_type {
        return full_name == "System.ValueType";
    }

    matches!(full_name.as_str(), "System.Object" | "System.MulticastDelegate")
}

fn write_instantiations(instantiations: &[(u64, String)], block: &mut String) {
    if instantiations.is_empty() {
        return;
    }

    let mut by_rva: BTreeMap<u64, Vec<&str>> = BTreeMap::new();

    for (rva, name) in instantiations {
        by_rva.entry(*rva).or_default().push(name);
    }

    block.push_str("\t/* GenericInstMethod:\n");

    for (rva, names) in by_rva {
        block.push_str(&format!("\t|\n\t|-RVA: 0x{rva:X}\n"));

        for name in names {
            block.push_str(&format!("\t|-{name}\n"));
        }
    }

    block.push_str("\t*/\n");
}
