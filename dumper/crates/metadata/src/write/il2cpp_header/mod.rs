use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{self, Write},
};

use rayon::prelude::*;

use super::c::{CTypes, GenericArguments, Registry, avoid_reserved, fix_name};
use crate::model::{GenericClassId, Metadata, TypeDefinition, TypeId, TypeRefId, TypeRefKind};

pub fn write(metadata: &Metadata, output: &mut dyn Write) -> io::Result<()> {
    let registry = Registry::new(metadata);
    let (structs, arrays) = structs(metadata, &registry);

    output.write_all(PRELUDE.as_bytes())?;
    write_structs(&structs, output)?;

    for (struct_name, element_type) in &arrays {
        write!(
            output,
            "struct {struct_name} {{\n\tIl2CppObject obj;\n\tIl2CppArrayBounds *bounds;\n\til2cpp_array_size_t \
             max_length;\n\t{element_type} m_Items[65535];\n}};\n"
        )?;
    }

    write_method_infos(metadata, &registry, output)
}

struct StructInfo {
    name: String,
    is_value_type: bool,
    parent: Option<String>,
    fields: Vec<StructField>,
    static_fields: Vec<StructField>,
    vtable: Vec<String>,
}

type BuiltStruct = (StructInfo, Vec<(String, String)>);

struct StructField {
    c_type: String,
    name: String,
}

fn structs(metadata: &Metadata, registry: &Registry) -> (Vec<StructInfo>, BTreeMap<String, String>) {
    let definitions: Vec<BuiltStruct> = metadata
        .type_ids()
        .collect::<Vec<_>>()
        .par_iter()
        .map(|&type_id| definition_struct(metadata, registry, type_id))
        .collect();
    let generic_classes: Vec<Option<BuiltStruct>> = metadata
        .generic_class_ids()
        .collect::<Vec<_>>()
        .par_iter()
        .map(|&class_id| generic_class_struct(metadata, registry, &definitions, class_id))
        .collect();
    let mut arrays = BTreeMap::new();
    let mut structs = Vec::with_capacity(definitions.len());

    for (info, found_arrays) in definitions.into_iter().chain(generic_classes.into_iter().flatten()) {
        for (struct_name, element_type) in found_arrays {
            arrays.entry(struct_name).or_insert(element_type);
        }

        structs.push(info);
    }

    (structs, arrays)
}

fn definition_struct(metadata: &Metadata, registry: &Registry, type_id: TypeId) -> BuiltStruct {
    let definition = metadata.type_definition(type_id);
    let mut types = CTypes::new(metadata, registry);
    let (fields, static_fields) = struct_fields(&mut types, definition, GenericArguments::NONE);
    let info = StructInfo {
        name: registry.type_name(type_id).unwrap_or_default().to_owned(),
        is_value_type: definition.is_value_type,
        parent: struct_parent(metadata, registry, definition),
        fields,
        static_fields,
        vtable: vtable(metadata, definition),
    };

    (info, types.arrays)
}

fn generic_class_struct(
    metadata: &Metadata,
    registry: &Registry,
    definitions: &[BuiltStruct],
    class_id: GenericClassId,
) -> Option<BuiltStruct> {
    let name = registry.generic_class_name(class_id)?;
    let class = metadata.generic_class(class_id)?;
    let (definition_info, _) = definitions.get(class.definition.index())?;
    let definition = metadata.type_definition(class.definition);
    let argument_types = class
        .instance
        .and_then(|instance| metadata.generic_instance(instance))
        .unwrap_or_default();
    let arguments = GenericArguments {
        first_parameter: definition
            .generic_container
            .map_or(0, |container| container.parameter_start),
        types: argument_types,
    };
    let mut types = CTypes::new(metadata, registry);
    let (fields, static_fields) = struct_fields(&mut types, definition, arguments);
    let info = StructInfo {
        name: name.to_owned(),
        is_value_type: definition_info.is_value_type,
        parent: definition_info.parent.clone(),
        fields,
        static_fields,
        vtable: definition_info.vtable.clone(),
    };

    Some((info, types.arrays))
}

fn struct_parent(metadata: &Metadata, registry: &Registry, definition: &TypeDefinition) -> Option<String> {
    if definition.is_value_type || definition.is_enum {
        return None;
    }

    let parent = definition_of(metadata, definition.parent?)?;
    let full_name = metadata.full_name(parent);

    if matches!(full_name.as_str(), "System.Object" | "System.Enum" | "System.Void") {
        return None;
    }

    registry.type_name(parent).map(str::to_owned)
}

fn definition_of(metadata: &Metadata, id: TypeRefId) -> Option<TypeId> {
    let definition = match metadata.type_ref_kind(id)? {
        TypeRefKind::ValueType(definition) | TypeRefKind::Class(definition) => definition,
        TypeRefKind::GenericInstance(class) => metadata.generic_class(class)?.definition,
        _ => return None,
    };

    metadata.get_type_definition(definition).map(|_| definition)
}

fn struct_fields(
    types: &mut CTypes<'_>,
    definition: &TypeDefinition,
    arguments: GenericArguments<'_>,
) -> (Vec<StructField>, Vec<StructField>) {
    let mut fields = Vec::new();
    let mut static_fields = Vec::new();
    let mut used = HashSet::new();

    for (position, field) in definition.fields.iter().enumerate() {
        if field.attributes.is_literal() {
            continue;
        }

        let mut name = fix_name(&field.name);

        if !used.insert(name.clone()) {
            name = format!("_{position}_{name}");
            used.insert(name.clone());
        }

        avoid_reserved(&mut name, &mut used);

        let c_type = types.of(field.type_ref, arguments).replace("**", "*");
        let field_struct = StructField { c_type, name };

        if field.attributes.is_static() {
            static_fields.push(field_struct);
        } else {
            fields.push(field_struct);
        }
    }

    (fields, static_fields)
}

fn vtable(metadata: &Metadata, definition: &TypeDefinition) -> Vec<String> {
    metadata
        .methods_of(definition)
        .filter(|(_, method)| method.attributes.is_virtual())
        .map(|(_, method)| fix_name(&method.name))
        .collect()
}

fn write_structs(structs: &[StructInfo], output: &mut dyn Write) -> io::Result<()> {
    let by_name: HashMap<&str, &StructInfo> = structs.iter().map(|info| (info.name.as_str(), info)).collect();
    let mut written = HashSet::with_capacity(structs.len());

    for info in structs {
        write_with_parents(&info.name, &by_name, &mut written, output)?;
    }

    Ok(())
}

fn write_with_parents<'a>(
    name: &'a str,
    by_name: &HashMap<&'a str, &'a StructInfo>,
    written: &mut HashSet<&'a str>,
    output: &mut dyn Write,
) -> io::Result<()> {
    if !written.insert(name) {
        return Ok(());
    }

    let Some(info) = by_name.get(name) else { return Ok(()) };

    if let Some(parent) = info.parent.as_deref()
        && by_name.contains_key(parent)
    {
        write_with_parents(parent, by_name, written, output)?;
    }

    write_struct(info, output)
}

fn write_struct(info: &StructInfo, output: &mut dyn Write) -> io::Result<()> {
    let name = &info.name;

    match &info.parent {
        Some(parent) => writeln!(output, "struct {name}_Fields : {parent}_Fields {{")?,
        None if !info.is_value_type => writeln!(output, "struct __attribute__((aligned(8))) {name}_Fields {{")?,
        None => writeln!(output, "struct {name}_Fields {{")?,
    }

    write_fields(&info.fields, output)?;
    writeln!(output, "}};")?;

    if !info.vtable.is_empty() {
        writeln!(output, "struct {name}_VTable {{")?;

        for (slot, method) in info.vtable.iter().enumerate() {
            writeln!(output, "\tVirtualInvokeData _{slot}_{method};")?;
        }

        writeln!(output, "}};")?;
    }

    writeln!(output, "struct {name}_c {{\n\tIl2CppClass_1 _1;")?;

    if info.static_fields.is_empty() {
        writeln!(output, "\tvoid* static_fields;")?;
    } else {
        writeln!(output, "\tstruct {name}_StaticFields* static_fields;")?;
    }

    writeln!(output, "\tIl2CppRGCTXData* rgctx_data;\n\tIl2CppClass_2 _2;")?;

    if info.vtable.is_empty() {
        writeln!(output, "\tVirtualInvokeData vtable[32];")?;
    } else {
        writeln!(output, "\t{name}_VTable vtable;")?;
    }

    writeln!(output, "}};\nstruct {name}_o {{")?;

    if !info.is_value_type {
        writeln!(output, "\t{name}_c *klass;\n\tvoid* monitor;")?;
    }

    writeln!(output, "\t{name}_Fields fields;\n}};")?;

    if !info.static_fields.is_empty() {
        writeln!(output, "struct {name}_StaticFields {{")?;
        write_fields(&info.static_fields, output)?;
        writeln!(output, "}};")?;
    }

    Ok(())
}

fn write_fields(fields: &[StructField], output: &mut dyn Write) -> io::Result<()> {
    for field in fields {
        let is_struct_pointer = field.c_type.ends_with("_o*") || field.c_type.ends_with("_array*");

        if is_struct_pointer {
            writeln!(output, "\tstruct {} {};", field.c_type, field.name)?;
        } else {
            writeln!(output, "\t{} {};", field.c_type, field.name)?;
        }
    }

    Ok(())
}

fn write_method_infos(metadata: &Metadata, registry: &Registry, output: &mut dyn Write) -> io::Result<()> {
    let mut generic_methods: Vec<_> = metadata
        .generic_methods()
        .iter()
        .filter(|generic_method| generic_method.spec.is_method_generic())
        .collect();
    let mut written = HashSet::new();

    generic_methods.sort_by_key(|generic_method| generic_method.rva);

    for generic_method in generic_methods {
        if !written.insert(generic_method.rva) {
            continue;
        }

        let declaring_type = metadata.method(generic_method.spec.method).declaring_type;
        let Some(class_name) = declaring_type.and_then(|type_id| registry.type_name(type_id)) else {
            continue;
        };
        let arguments = generic_method
            .spec
            .method_instance
            .and_then(|instance| metadata.generic_instance(instance))
            .unwrap_or_default();
        let rgctxs: Vec<(bool, &str)> = arguments
            .iter()
            .filter_map(|&argument| rgctx_entry(metadata, registry, argument))
            .collect();

        write_method_info(output, generic_method.rva, class_name, &rgctxs)?;
    }

    Ok(())
}

fn rgctx_entry<'a>(metadata: &Metadata, registry: &'a Registry, argument: TypeRefId) -> Option<(bool, &'a str)> {
    let name = match metadata.type_ref_kind(argument)? {
        TypeRefKind::TypeParameter(_) | TypeRefKind::MethodParameter(_) => return None,
        TypeRefKind::GenericInstance(class) => registry.generic_class_name(class)?,
        _ => registry.by_full_name(metadata.reflection_name(argument))?,
    };

    Some((is_rgctx_value_type(metadata, argument), name))
}

fn is_rgctx_value_type(metadata: &Metadata, argument: TypeRefId) -> bool {
    let Some(kind) = metadata.type_ref_kind(argument) else {
        return false;
    };
    let definition = match kind {
        kind if kind.is_primitive_value() => return true,
        TypeRefKind::ValueType(definition) => definition,
        TypeRefKind::GenericInstance(class) => match metadata.generic_class(class) {
            Some(class) => class.definition,
            None => return false,
        },
        _ => return false,
    };

    metadata
        .get_type_definition(definition)
        .is_some_and(|definition| definition.is_value_type && !definition.is_enum)
}

fn write_method_info(output: &mut dyn Write, rva: u64, class_name: &str, rgctxs: &[(bool, &str)]) -> io::Result<()> {
    if !rgctxs.is_empty() {
        writeln!(output, "struct MethodInfo_{rva:X}_RGCTXs {{")?;

        for (slot, (is_value_type, name)) in rgctxs.iter().enumerate() {
            let pointer = if *is_value_type { "Il2CppType*" } else { "Il2CppClass*" };

            writeln!(output, "\t{pointer} _{slot}_{name};")?;
        }

        writeln!(output, "}};")?;
    }

    write!(
        output,
        "struct MethodInfo_{rva:X} {{\n\tIl2CppMethodPointer methodPointer;\n\tvoid* invoker_method;\n\tconst char* \
         name;\n\t{class_name}_c *klass;\n\tconst Il2CppType *return_type;\n\tconst void* parameters;\n"
    )?;

    if rgctxs.is_empty() {
        writeln!(output, "\tconst Il2CppRGCTXData* rgctx_data;")?;
    } else {
        writeln!(output, "\tconst MethodInfo_{rva:X}_RGCTXs* rgctx_data;")?;
    }

    output.write_all(
        b"\tunion\n\t{\n\t\tconst void* genericMethod;\n\t\tconst void* genericContainer;\n\t};\n\tuint32_t token;\n\t\
          uint16_t flags;\n\tuint16_t iflags;\n\tuint16_t slot;\n\tuint8_t parameters_count;\n\tuint8_t bitflags;\n};\n",
    )
}

const PRELUDE: &str = include_str!("prelude.h");
