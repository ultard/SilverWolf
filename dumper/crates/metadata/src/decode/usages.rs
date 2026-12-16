use std::collections::HashSet;

use anyhow::{Context, Result, bail};
use rayon::prelude::*;

use super::{Source, discover::Registration};
use crate::decrypt::usages::{self as usage_keys, RawUsagePair};
use crate::decrypt::{registration as layout, strings};
use crate::{
    Warning,
    model::{
        GenericInstanceId, GenericMethod, Method, MethodId, MethodSpec, MethodSpecId, TypeRef, TypeRefId, Usage,
        UsageTarget,
    },
};

const METHOD_SPEC_SIZE: usize = 12;
const METHOD_SPEC_METHOD_INSTANCE: usize = 4;
const METHOD_SPEC_CLASS_INSTANCE: usize = 8;

const GENERIC_METHOD_ENTRY_SIZE: usize = 12;
const GENERIC_METHOD_FALLBACK: usize = 4;
const GENERIC_METHOD_POINTER: usize = 8;

const SHARED_METHOD_POINTER: u16 = u16::MAX;
const MAX_STRING_LITERAL_LENGTH: usize = 0x10000;

const USAGE_TYPE_INFO: u32 = 1;
const USAGE_METHOD_DEFINITION: u32 = 3;
const USAGE_STRING_LITERAL: u32 = 5;
const USAGE_METHOD_SPEC: u32 = 6;

pub(super) struct Usages {
    pub generic_methods: Vec<GenericMethod>,
    pub usages: Vec<Usage>,
    pub warnings: Vec<Warning>,
}

pub(super) fn decode(
    source: &Source<'_>,
    methods: &[Method],
    type_refs: &[TypeRef],
    registration: &Registration,
) -> Result<Usages> {
    let specs = MethodSpecs { source, methods };
    let generic_methods = generic_methods(source, &specs, registration.code_registration)?;
    let (usages, warnings) = usages(source, &specs, type_refs, registration.metadata_usages)?;

    Ok(Usages {
        generic_methods,
        usages,
        warnings,
    })
}

struct MethodSpecs<'a, 's> {
    source: &'a Source<'s>,
    methods: &'a [Method],
}

impl MethodSpecs<'_, '_> {
    fn get(&self, index: u32) -> Option<MethodSpec> {
        let offset = self.source.header.method_specs as usize + index as usize * METHOD_SPEC_SIZE;
        let method = self.source.payload_u32(offset)?;
        let has_type = self
            .methods
            .get(method as usize)
            .is_some_and(|method| method.declaring_type.is_some());

        if !has_type {
            return None;
        }

        let instance = |field: usize| {
            let raw = self.source.payload_u32(offset + field).map_or(-1, |value| value as i32);

            (raw >= 0).then_some(GenericInstanceId(raw as u32))
        };

        Some(MethodSpec {
            method: MethodId(method),
            class_instance: instance(METHOD_SPEC_CLASS_INSTANCE),
            method_instance: instance(METHOD_SPEC_METHOD_INSTANCE),
        })
    }
}

fn generic_methods(
    source: &Source<'_>,
    specs: &MethodSpecs<'_, '_>,
    code_registration: u32,
) -> Result<Vec<GenericMethod>> {
    let pointers = source.pointer(
        "Il2CppCodeRegistration.genericMethodPointers",
        code_registration + layout::GENERIC_METHOD_POINTERS,
    )?;

    let shared_pointers = source.pointer(
        "Il2CppCodeRegistration shared generic method pointers",
        code_registration + layout::SHARED_GENERIC_METHOD_POINTERS,
    )?;

    let image_base = source.image.image_base();
    let table = source.header.generic_method_table as usize;

    let generic_methods = (0..source.header.generic_method_count)
        .into_par_iter()
        .filter_map(|index| {
            let offset = table + index as usize * GENERIC_METHOD_ENTRY_SIZE;
            let spec_index = source.payload_u32(offset)?;

            let fallback = source
                .payload_u32(offset + GENERIC_METHOD_FALLBACK)
                .map_or(-1, |value| value as i32);

            let pointer_index = source
                .payload_bytes(offset + GENERIC_METHOD_POINTER, 2)
                .map_or(SHARED_METHOD_POINTER, |bytes| u16::from_le_bytes([bytes[0], bytes[1]]));

            let spec = specs.get(spec_index)?;
            let pointer_rva = match pointer_index {
                SHARED_METHOD_POINTER if fallback >= 0 => shared_pointers + fallback as u32 * 8,
                SHARED_METHOD_POINTER => return None,
                index => pointers + u32::from(index) * 8,
            };

            let pointer = source
                .image
                .read_u64(pointer_rva)
                .filter(|&pointer| pointer > image_base)?;

            Some(GenericMethod {
                spec_id: MethodSpecId(spec_index),
                spec,
                rva: pointer - image_base,
            })
        })
        .collect();

    Ok(generic_methods)
}

struct SlotArrays {
    type_infos: u64,
    methods: u64,
    string_literals: u64,
}

impl SlotArrays {
    fn slot(&self, pair: &RawUsagePair) -> u64 {
        let array = match pair.kind {
            USAGE_TYPE_INFO => self.type_infos,
            USAGE_METHOD_DEFINITION | USAGE_METHOD_SPEC => self.methods,
            USAGE_STRING_LITERAL => self.string_literals,
            _ => 0,
        };

        array + 8 * u64::from(pair.slot)
    }
}

fn usages(
    source: &Source<'_>,
    specs: &MethodSpecs<'_, '_>,
    type_refs: &[TypeRef],
    metadata_usages: u32,
) -> Result<(Vec<Usage>, Vec<Warning>)> {
    let array = |offset: u32, what| source.pointer(what, metadata_usages + offset).map(u64::from);
    let slot_arrays = SlotArrays {
        type_infos: array(layout::USAGE_TYPE_INFOS, "type info usages")?,
        methods: array(layout::USAGE_METHODS, "method usages")?,
        string_literals: array(layout::USAGE_STRING_LITERALS, "string literal usages")?,
    };

    let pairs = (0..usage_pair_count(source)?)
        .into_par_iter()
        .map(|index| {
            let entry = source.payload_entry("usage pair", source.header.usage_pairs, index, usage_keys::PAIR_SIZE)?;

            Ok(usage_keys::decode_pair(entry, index))
        })
        .collect::<Result<Vec<_>>>()?;

    let kept = first_use_of_each_slot(&pairs, &slot_arrays, specs.methods);
    let resolved: Vec<Option<Usage>> = kept
        .par_iter()
        .map(|&(pair, slot)| {
            let target = resolve(source, specs, type_refs, pair)?;

            Some(Usage { slot, target })
        })
        .collect();

    let unresolved = resolved.iter().filter(|usage| usage.is_none()).count();
    let warnings = match unresolved {
        0 => Vec::new(),
        unresolved => vec![Warning::UnresolvedUsages {
            unresolved,
            total: kept.len(),
        }],
    };

    Ok((resolved.into_iter().flatten().collect(), warnings))
}

fn first_use_of_each_slot(
    pairs: &[RawUsagePair],
    slot_arrays: &SlotArrays,
    methods: &[Method],
) -> Vec<(RawUsagePair, u64)> {
    let mut seen = HashSet::new();

    pairs
        .iter()
        .filter_map(|pair| {
            let slot = slot_arrays.slot(pair);
            let is_shown = match pair.kind {
                USAGE_TYPE_INFO | USAGE_STRING_LITERAL | USAGE_METHOD_SPEC => true,
                USAGE_METHOD_DEFINITION => methods
                    .get(pair.source as usize)
                    .is_some_and(|method| method.declaring_type.is_some()),
                _ => false,
            };

            (is_shown && seen.insert(slot)).then_some((*pair, slot))
        })
        .collect()
}

fn resolve(
    source: &Source<'_>,
    specs: &MethodSpecs<'_, '_>,
    type_refs: &[TypeRef],
    pair: RawUsagePair,
) -> Option<UsageTarget> {
    match pair.kind {
        USAGE_TYPE_INFO => {
            let is_known = (pair.source as usize) < type_refs.len();

            is_known.then_some(UsageTarget::TypeInfo(TypeRefId(pair.source)))
        }
        USAGE_METHOD_DEFINITION => Some(UsageTarget::Method(MethodId(pair.source))),
        USAGE_STRING_LITERAL => string_literal(source, pair.source)
            .filter(|literal| !literal.is_empty())
            .map(UsageTarget::StringLiteral),
        _ => specs.get(pair.source).map(|spec| UsageTarget::MethodSpec {
            id: MethodSpecId(pair.source),
            spec,
        }),
    }
}

/// The usage lists split the pair table by assembly; the start of the last list is the number of pairs.
fn usage_pair_count(source: &Source<'_>) -> Result<u32> {
    let header = &source.header;
    let span = header.usage_pairs.wrapping_sub(header.usage_lists);

    if header.usage_pairs < header.usage_lists || span < 8 || !span.is_multiple_of(4) {
        bail!("the usage list table has an implausible span of {span:#x}");
    }

    let list_count = span / 4 - 1;
    let start_of = |index: u32| {
        let raw = source
            .payload_u32(header.usage_lists as usize + index as usize * 4)
            .with_context(|| format!("usage list {index} lies outside global-metadata.dat"))?;

        Ok::<_, anyhow::Error>(usage_keys::list_start(raw, index))
    };
    let first = start_of(0)?;

    if first != 0 {
        bail!("usage list 0 starts at {first}, expected 0");
    }

    let mut previous = 0;

    for index in 1..=list_count {
        let start = start_of(index)?;

        if start < previous {
            bail!("usage list {index} starts at {start}, before {previous}");
        }

        previous = start;
    }

    Ok(previous)
}

fn string_literal(source: &Source<'_>, index: u32) -> Option<String> {
    let table = source.header.string_literals as usize + index as usize * 4;

    let start = strings::literal_offset(source.payload_u32(table)?, index);
    let end = strings::literal_offset(source.payload_u32(table + 4)?, index + 1);

    let length = end.wrapping_sub(start) as usize;
    if length == 0 || length > MAX_STRING_LITERAL_LENGTH {
        return None;
    }

    let distance = i64::from(source.header.string_literal_data)
        + i64::from(start.wrapping_add(strings::LITERAL_OFFSET_BIAS) as i32);

    let offset = usize::try_from(source.payload_offset as i64 + distance).ok()?;
    let encrypted = source.global.get(offset..offset + length.div_ceil(8) * 8)?;
    let plain = strings::literal_keystream(index).decrypt(encrypted, length);

    Some(String::from_utf8_lossy(&plain).into_owned())
}
