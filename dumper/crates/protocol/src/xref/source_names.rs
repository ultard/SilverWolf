//! The C# compiler caches a delegate made from a method group in a static field of a nested `<>O` class and names the
//! field after the method: `<304>__SendGetAvatarDataCsReq`. The obfuscator renames the method but not the field, so the
//! code that fills the field pairs each obfuscated method with its source name.

use std::collections::HashMap;

use iced_x86::{Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};
use rayon::prelude::*;

use metadata::Metadata;
use metadata::model::UsageTarget;
use pe::Image;

use crate::naming::readable_name;

use super::client_classes::compiled_rva;
use super::functions::FunctionTable;

const DELEGATE_CACHE_CLASS: &str = "<>O";
const MAX_FUNCTION_SIZE: u32 = 4 * 1024 * 1024;

pub fn rename_cached_methods(metadata: &Metadata, functions: &mut FunctionTable) {
    let method_by_slot: HashMap<u32, u32> = metadata
        .usages()
        .iter()
        .filter_map(|usage| {
            let UsageTarget::Method(method) = usage.target else {
                return None;
            };
            let rva = compiled_rva(metadata.method(method).rva)?;

            Some((u32::try_from(usage.slot).ok()?, rva))
        })
        .collect();

    let mut functions_by_owner: HashMap<&str, Vec<usize>> = HashMap::new();

    for (index, function) in functions.functions.iter().enumerate() {
        functions_by_owner
            .entry(function.declaring_type_name())
            .or_default()
            .push(index);
    }

    let image = metadata.game_assembly();
    let filled: Vec<(u32, String)> = delegate_caches(metadata)
        .par_iter()
        .flat_map_iter(|cache| {
            let owner_functions = functions_by_owner
                .get(cache.owner.as_str())
                .map_or(&[][..], Vec::as_slice);

            owner_functions
                .iter()
                .flat_map(|&index| filled_fields(&image, functions, index, cache, &method_by_slot))
                .collect::<Vec<_>>()
        })
        .collect();

    let mut source_names: HashMap<u32, Option<String>> = HashMap::new();

    for (method, name) in filled {
        let known = source_names.entry(method).or_insert_with(|| Some(name.clone()));
        if known.as_deref() != Some(name.as_str()) {
            *known = None;
        }
    }

    for (method, name) in source_names {
        let Some(name) = name else { continue };
        let Some(index) = functions.index_of(method) else {
            continue;
        };

        let function = &mut functions.functions[index];
        if readable_name(function.method_name()).is_some() {
            continue;
        }

        function.name = format!("{}.{name}", function.declaring_type_name());
    }
}

struct DelegateCache {
    owner: String,
    name_by_offset: HashMap<u32, String>,
}

fn delegate_caches(metadata: &Metadata) -> Vec<DelegateCache> {
    let mut caches = Vec::new();

    for class in metadata.type_ids() {
        let definition = metadata.type_definition(class);

        if definition.name != DELEGATE_CACHE_CLASS {
            continue;
        }

        let full_name = metadata.full_name(class);
        let Some(owner) = full_name
            .strip_suffix(DELEGATE_CACHE_CLASS)
            .and_then(|owner| owner.strip_suffix('.'))
        else {
            continue;
        };
        let name_by_offset = definition
            .fields
            .iter()
            .filter(|field| field.attributes.is_static())
            .filter_map(|field| Some((field.offset, cached_method_name(&field.name)?.to_owned())))
            .collect();

        caches.push(DelegateCache {
            owner: owner.to_owned(),
            name_by_offset,
        });
    }

    caches
}

fn cached_method_name(field_name: &str) -> Option<&str> {
    let (ordinal, method) = field_name.strip_prefix('<')?.split_once(">__")?;
    let is_ordinal = !ordinal.is_empty() && ordinal.bytes().all(|byte| byte.is_ascii_digit());

    (is_ordinal && readable_name(method).is_some()).then_some(method)
}

fn filled_fields(
    image: &Image<'_>,
    functions: &FunctionTable,
    function_index: usize,
    cache: &DelegateCache,
    method_by_slot: &HashMap<u32, u32>,
) -> Vec<(u32, String)> {
    let function = &functions.functions[function_index];
    let size = functions.size_of(function_index, MAX_FUNCTION_SIZE);
    let Some(code) = image.bytes_in_section(function.rva, size as usize) else {
        return Vec::new();
    };

    let mut filled = Vec::new();
    let mut pending_method = None;
    let mut previous = Instruction::default();
    let mut instruction = Instruction::default();
    let mut decoder = Decoder::with_ip(64, code, u64::from(function.rva), DecoderOptions::NONE);

    while decoder.can_decode() {
        decoder.decode_out(&mut instruction);

        if let Some(method) = loaded_slot(&instruction).and_then(|slot| method_by_slot.get(&slot)) {
            pending_method = Some(*method);
        } else if let Some(name) = stored_field(&instruction, &previous, cache)
            && let Some(method) = pending_method.take()
        {
            filled.push((method, name.to_owned()));
        }

        previous = instruction;
    }

    filled
}

fn loaded_slot(instruction: &Instruction) -> Option<u32> {
    let is_load = instruction.mnemonic() == Mnemonic::Mov && instruction.op1_kind() == OpKind::Memory;
    if !is_load || !instruction.is_ip_rel_memory_operand() {
        return None;
    }

    u32::try_from(instruction.ip_rel_memory_address()).ok()
}

fn stored_field<'a>(instruction: &Instruction, previous: &Instruction, cache: &'a DelegateCache) -> Option<&'a str> {
    let is_register_store = instruction.mnemonic() == Mnemonic::Mov
        && instruction.op0_kind() == OpKind::Memory
        && instruction.op1_kind() == OpKind::Register
        && instruction.memory_index() == Register::None;
    let base = instruction.memory_base();
    let is_base_just_loaded = loaded_slot(previous).is_some() && previous.op0_register() == base;
    if !is_register_store || !is_base_just_loaded {
        return None;
    }

    let offset = u32::try_from(instruction.memory_displacement64()).ok()?;

    cache.name_by_offset.get(&offset).map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_field_names_give_the_method_name() {
        assert_eq!(
            cached_method_name("<304>__SendGetAvatarDataCsReq"),
            Some("SendGetAvatarDataCsReq")
        );
        assert_eq!(cached_method_name("<0>___RefreshRtt"), Some("_RefreshRtt"));
        assert_eq!(cached_method_name("<>9__0_0"), None);
        assert_eq!(cached_method_name("<1>__KCPEJAKBJPC"), None);
    }
}
