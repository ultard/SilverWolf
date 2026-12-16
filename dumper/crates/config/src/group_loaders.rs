use std::collections::HashMap;

use anyhow::{Context, Result};
use iced_x86::{Instruction, Mnemonic, OpKind, Register};

use decoder::{Decoder, Program};
use metadata::code::{is_call_to, is_immediate, near_call_target};
use metadata::model::TypeId;

const MANIFEST_CLASS: &str = "RPG.GameCore.ConfigManifest";
const LIST_BY_GROUP_METHOD: &str = "GetConfigListByType";
const GROUP_ENUM: &str = "RPG.GameCore.JsonConfigListType";
const LOADER_CALL_DEPTH: usize = 2;

pub fn group_root_types(decoder: &Decoder) -> Result<HashMap<String, Vec<TypeId>>> {
    let program = decoder.program();
    let metadata = program.metadata;
    let manifest = metadata
        .type_named(MANIFEST_CLASS)
        .with_context(|| format!("the client has no {MANIFEST_CLASS}"))?;
    let list_by_group = metadata
        .method_rva(manifest, LIST_BY_GROUP_METHOD)
        .with_context(|| format!("{MANIFEST_CLASS} has no compiled {LIST_BY_GROUP_METHOD}"))?;
    let group_enum = metadata
        .type_named(GROUP_ENUM)
        .with_context(|| format!("the client has no {GROUP_ENUM}"))?;
    let group_names = metadata.enum_names(group_enum);
    let type_by_reader = decoder.readers().type_by_reader();

    let mut root_types: HashMap<String, Vec<TypeId>> = HashMap::new();
    for caller in program.code.callers(list_by_group) {
        let instructions = program.code.instructions(caller);
        let loaded = loaded_groups(&instructions, list_by_group, |target| {
            read_type(program, &type_by_reader, target)
        });

        for (group, root_type) in loaded {
            let Some(name) = group_names.get(&group) else {
                continue;
            };

            let candidates = root_types.entry(name.clone()).or_default();
            if !candidates.contains(&root_type) {
                candidates.push(root_type);
            }
        }
    }

    Ok(root_types)
}

fn loaded_groups(
    instructions: &[Instruction],
    list_by_group: u64,
    read_type: impl Fn(u64) -> Option<TypeId>,
) -> Vec<(i64, TypeId)> {
    let mut group_in_edx = None;
    let mut listed_group = None;
    let mut loaded = Vec::new();

    for instruction in instructions {
        if let Some(group) = immediate_into_edx(instruction) {
            group_in_edx = Some(group);
            continue;
        }

        if is_call_to(instruction, list_by_group) {
            listed_group = group_in_edx.take();
            continue;
        }

        let (Some(target), Some(group)) = (near_call_target(instruction), listed_group) else {
            continue;
        };
        let Some(root_type) = read_type(target) else {
            continue;
        };

        loaded.push((group, root_type));
        listed_group = None;
    }

    loaded
}

fn immediate_into_edx(instruction: &Instruction) -> Option<i64> {
    let writes_edx =
        instruction.op0_kind() == OpKind::Register && instruction.op0_register().full_register() == Register::RDX;
    if !writes_edx {
        return None;
    }

    let clears_edx = instruction.mnemonic() == Mnemonic::Xor
        && instruction.op1_kind() == OpKind::Register
        && instruction.op1_register() == instruction.op0_register();
    if clears_edx {
        return Some(0);
    }

    let moves_immediate = instruction.mnemonic() == Mnemonic::Mov && is_immediate(instruction.op1_kind());

    moves_immediate.then(|| instruction.immediate(1) as i64)
}

fn read_type(program: &Program, type_by_reader: &HashMap<u64, TypeId>, function: u64) -> Option<TypeId> {
    let mut level = vec![function];

    for _ in 0..=LOADER_CALL_DEPTH {
        if let Some(&type_id) = level.iter().find_map(|function| type_by_reader.get(function)) {
            return Some(type_id);
        }

        level = level
            .iter()
            .flat_map(|&function| {
                program
                    .code
                    .instructions(function)
                    .iter()
                    .filter_map(near_call_target)
                    .collect::<Vec<_>>()
            })
            .collect();
    }

    None
}
