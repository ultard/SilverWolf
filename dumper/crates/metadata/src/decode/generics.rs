use rayon::prelude::*;

use pe::Image;

use crate::decrypt::{registration, tables};

use super::{
    Source,
    type_refs::{TypeRefTable, entry_index},
};
use crate::{
    Warning,
    model::{
        ArrayType, GenericClass, GenericInstanceId, GenericParameter, TypeDefinition, TypeId, TypeRef, TypeRefFormat,
        TypeRefId, TypeRefKind,
    },
};

const GENERIC_CLASS_ENTRY_SIZE: usize = 8;
const GENERIC_INSTANCE_SIZE: u32 = 16;
const ARRAY_TYPE_SIZE: u32 = 32;
const MAX_GENERIC_PARAMETERS: u32 = 64;
const MAX_GENERIC_ARGUMENTS: u32 = 1024;

pub(super) struct Generics {
    pub parameters: Vec<GenericParameter>,
    pub classes: Vec<Option<GenericClass>>,
    pub instances: Vec<Option<Vec<TypeRefId>>>,
    pub array_types: Vec<Option<ArrayType>>,
    pub warnings: Vec<Warning>,
}

pub(super) fn decode(
    source: &Source<'_>,
    types: &[TypeDefinition],
    type_refs: &TypeRefTable,
    metadata_registration: u32,
    used_instances: impl Iterator<Item = GenericInstanceId>,
) -> Generics {
    let mut warnings = Vec::new();
    let classes = classes(source);
    let class_instances = classes.iter().flatten().filter_map(|class| class.instance);
    let instance_count = class_instances
        .chain(used_instances)
        .map(|instance| instance.0)
        .max()
        .map_or(0, |last| last + 1);
    let instances = table_at(
        source,
        metadata_registration + registration::GENERIC_INSTANCES,
        &mut warnings,
    )
    .map(|table| instances(source.image, type_refs, table, instance_count))
    .unwrap_or_default();
    let array_count = type_refs
        .entries
        .iter()
        .filter_map(|type_ref| match type_ref.kind {
            TypeRefKind::Array(array) => Some(array.0 + 1),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    let array_types = table_at(source, metadata_registration + registration::ARRAY_TYPES, &mut warnings)
        .map(|table| array_types(source.image, type_refs, table, array_count))
        .unwrap_or_default();

    warn_missing(&mut warnings, "generic instances", &instances);
    warn_missing(&mut warnings, "array types", &array_types);

    Generics {
        parameters: parameters(source, types, &type_refs.entries),
        classes,
        instances,
        array_types,
        warnings,
    }
}

fn table_at(source: &Source<'_>, pointer_rva: u32, warnings: &mut Vec<Warning>) -> Option<u32> {
    let table = source.image.read_pointer(pointer_rva);

    if table.is_none() {
        warnings.push(Warning::TablePointerOutside { pointer_rva });
    }

    table
}

fn warn_missing<T>(warnings: &mut Vec<Warning>, table: &'static str, entries: &[Option<T>]) {
    let missing = entries.iter().filter(|entry| entry.is_none()).count();

    if missing > 0 {
        warnings.push(Warning::Undecoded {
            table,
            missing,
            total: entries.len(),
        });
    }
}

fn classes(source: &Source<'_>) -> Vec<Option<GenericClass>> {
    let header = &source.header;

    (0..header.generic_class_count)
        .map(|index| {
            let entry = source
                .startup_entry("generic class", header.generic_classes, index, GENERIC_CLASS_ENTRY_SIZE)
                .ok()?;
            let instance = entry.u32(4) as i32;

            Some(GenericClass {
                definition: TypeId(entry.u32(0)),
                instance: (instance >= 0).then_some(GenericInstanceId(instance as u32)),
            })
        })
        .collect()
}

fn parameters(source: &Source<'_>, types: &[TypeDefinition], type_refs: &[TypeRef]) -> Vec<GenericParameter> {
    let from_containers = types
        .iter()
        .filter_map(|definition| definition.generic_container)
        .filter(|container| container.parameter_count <= MAX_GENERIC_PARAMETERS)
        .map(|container| container.parameter_start + container.parameter_count);
    let from_type_refs = type_refs
        .iter()
        .filter_map(|type_ref| type_ref.kind.generic_parameter())
        .map(|parameter| parameter.0 + 1);
    let count = from_containers.chain(from_type_refs).max().unwrap_or(0);

    (0..count)
        .map_while(|index| {
            let entry = source
                .payload_entry(
                    "generic parameter",
                    source.header.generic_parameters,
                    index,
                    tables::GENERIC_PARAMETER_SIZE,
                )
                .ok()?;
            let raw = tables::decode_generic_parameter(entry, index);

            Some(GenericParameter {
                name: source.string(raw.name).unwrap_or_default(),
                owner: raw.owner,
                number: raw.number,
            })
        })
        .collect()
}

fn instances(image: &Image<'_>, type_refs: &TypeRefTable, table: u32, count: u32) -> Vec<Option<Vec<TypeRefId>>> {
    (0..count)
        .into_par_iter()
        .map(|index| {
            instance(
                image,
                type_refs.rva,
                type_refs.format,
                table + index * GENERIC_INSTANCE_SIZE,
            )
        })
        .collect()
}

fn instance(image: &Image<'_>, type_ref_table: u32, format: TypeRefFormat, rva: u32) -> Option<Vec<TypeRefId>> {
    let argument_count = image.read_u32(rva).filter(|&count| count <= MAX_GENERIC_ARGUMENTS)?;
    let arguments = image.read_pointer(rva + 8)?;

    (0..argument_count)
        .map(|position| {
            let argument = image.read_u64(arguments + position * 8)?;

            entry_index(image, type_ref_table, format, argument).map(TypeRefId)
        })
        .collect()
}

fn array_types(image: &Image<'_>, type_refs: &TypeRefTable, table: u32, count: u32) -> Vec<Option<ArrayType>> {
    (0..count)
        .map(|index| {
            let rva = table + index * ARRAY_TYPE_SIZE;
            let element = entry_index(image, type_refs.rva, type_refs.format, image.read_u64(rva)?)?;

            Some(ArrayType {
                element: TypeRefId(element),
                rank: image.read_u8(rva + 8)?,
            })
        })
        .collect()
}
