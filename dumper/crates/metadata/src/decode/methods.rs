use anyhow::{Context, Result};
use rayon::prelude::*;

use super::Source;
use crate::decrypt::{registration, tables};
use crate::model::{Method, MethodAttributes, Parameter, TypeDefinition, TypeId, TypeRefId};

const NO_SLOT: u16 = u16::MAX;
const NO_INVOKER: u16 = u16::MAX;
const NO_NAME: u32 = u32::MAX;

struct CodeTables {
    method_pointers: u32,
    invoker_pointers: u32,
    invoker_count: u32,
}

pub(super) fn decode(source: &Source<'_>, types: &[TypeDefinition], code_registration: u32) -> Result<Vec<Method>> {
    let declaring_types = declaring_types(types);
    let code_tables = code_tables(source, code_registration)?;

    (0..declaring_types.len() as u32)
        .into_par_iter()
        .map(|index| decode_method(source, &code_tables, index, declaring_types[index as usize]))
        .collect()
}

fn declaring_types(types: &[TypeDefinition]) -> Vec<Option<TypeId>> {
    let method_count = types.iter().map(|definition| definition.methods.end).max().unwrap_or(0);
    let mut declaring_types = vec![None; method_count as usize];

    for (index, definition) in types.iter().enumerate() {
        let range = definition.methods.start as usize..definition.methods.end as usize;

        declaring_types[range].fill(Some(TypeId(index as u32)));
    }

    declaring_types
}

fn code_tables(source: &Source<'_>, code_registration: u32) -> Result<CodeTables> {
    let invoker_count_rva = code_registration + registration::INVOKER_COUNT;
    let raw_invoker_count = source.image.read_u32(invoker_count_rva).with_context(|| {
        format!(
            "Il2CppCodeRegistration.invokerPointersCount at rva {invoker_count_rva:#x} lies outside GameAssembly.dll"
        )
    })?;

    Ok(CodeTables {
        method_pointers: source.pointer(
            "Il2CppCodeRegistration.methodPointers",
            code_registration + registration::METHOD_POINTERS,
        )?,
        invoker_pointers: source.pointer(
            "Il2CppCodeRegistration.invokerPointers",
            code_registration + registration::INVOKER_POINTERS,
        )?,
        invoker_count: registration::invoker_count(raw_invoker_count),
    })
}

fn decode_method(
    source: &Source<'_>,
    code_tables: &CodeTables,
    index: u32,
    declaring_type: Option<TypeId>,
) -> Result<Method> {
    let entry = source.payload_entry("method", source.header.methods, index, tables::METHOD_SIZE)?;
    let raw = tables::decode_method(entry, index);
    let parameter_count = if raw.parameter_start >= 0 {
        raw.parameter_count
    } else {
        0
    };
    let parameters = (0..parameter_count)
        .map(|position| decode_parameter(source, raw.parameter_start as u32 + position))
        .collect::<Result<Vec<_>>>()?;
    let pointer_rva = code_tables.method_pointers + index * 8;
    let pointer = source
        .image
        .read_u64(pointer_rva)
        .with_context(|| format!("the method pointer at rva {pointer_rva:#x} lies outside GameAssembly.dll"))?;

    Ok(Method {
        name: source.string(raw.name)?,
        declaring_type,
        attributes: MethodAttributes(raw.flags),
        slot: (raw.slot != NO_SLOT).then_some(raw.slot),
        return_type: TypeRefId(raw.return_type),
        parameters,
        rva: pointer.saturating_sub(source.image.image_base()),
        invoker_rva: invoker_rva(source, code_tables, index),
    })
}

fn decode_parameter(source: &Source<'_>, index: u32) -> Result<Parameter> {
    let entry = source.payload_entry("parameter", source.header.parameters, index, tables::PARAMETER_SIZE)?;
    let raw = tables::decode_parameter(entry, index);
    let name = if raw.name == NO_NAME {
        String::new()
    } else {
        source.string(raw.name)?
    };

    Ok(Parameter {
        name,
        type_ref: TypeRefId(raw.type_ref),
    })
}

fn invoker_rva(source: &Source<'_>, code_tables: &CodeTables, method_index: u32) -> Option<u64> {
    let entry = source.payload_bytes(source.header.invoker_indices as usize + method_index as usize * 2, 2)?;
    let invoker_index = u16::from_le_bytes([entry[0], entry[1]]);

    if invoker_index == NO_INVOKER || u32::from(invoker_index) >= code_tables.invoker_count {
        return None;
    }

    let pointer = source
        .image
        .read_u64(code_tables.invoker_pointers + u32::from(invoker_index) * 8)?;
    let image_base = source.image.image_base();

    (pointer > image_base).then(|| pointer - image_base)
}
