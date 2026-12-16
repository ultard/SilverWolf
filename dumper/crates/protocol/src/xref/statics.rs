//! Static fields. The client keeps every static field of reference type in one block on the heap, reached through a
//! global pointer, and every static value inline in the image, at a fixed base plus the field's offset. The metadata
//! gives each static field its offset, unique across the client, so `GlobalVars.s_NetworkManager` at `0x1580` reads as
//! `mov rax, [98B25C8h]; mov rbx, [rax+1580h]`, and `GlobalVars.s_OpenEntityTickLod` at `0x774` as `[98B2D44h]`. The
//! static constructors, which fill the fields of their own class, tell where the pointer and the base are.

use std::collections::HashMap;

use iced_x86::{Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};
use rayon::prelude::*;

use metadata::Metadata;
use metadata::model::{Field, TypeId, TypeRefId, TypeRefKind};
use metadata::write::csharp::CSharpNames;
use pe::Image;

use crate::naming::readable_name;

use super::functions::{FunctionTable, definition_of, reference_class};

const STATIC_CONSTRUCTOR_SUFFIX: &str = "..cctor";
const MAX_CONSTRUCTOR_SIZE: u32 = 64 * 1024;
const MIN_VOTES: usize = 3;
const MIN_AGREEMENT: f64 = 0.9;

pub struct StaticFields {
    pub fields: Vec<StaticField>,
    reference_by_offset: HashMap<u32, usize>,
    value_by_offset: HashMap<u32, usize>,
    block_pointer: Option<u32>,
    value_base: Option<u32>,
}

pub struct StaticField {
    pub class: usize,
    pub name: Option<String>,
    pub field_class: Option<usize>,
    pub type_name: String,
    is_value: bool,
    offset: u32,
}

#[derive(Default)]
struct Votes {
    pointers: HashMap<u32, (usize, usize)>,
    value_bases: HashMap<u32, usize>,
}

impl StaticFields {
    pub fn load(metadata: &Metadata, names: &CSharpNames, functions: &FunctionTable) -> Self {
        let fields: Vec<StaticField> = metadata
            .type_ids()
            .collect::<Vec<TypeId>>()
            .into_par_iter()
            .flat_map_iter(|class| static_fields(metadata, names, class))
            .collect();

        let reference_by_offset = unique_offsets(&fields, false);
        let value_by_offset = unique_offsets(&fields, true);
        let mut fields_of_class: HashMap<usize, Vec<usize>> = HashMap::new();
        for (index, field) in fields.iter().enumerate() {
            fields_of_class.entry(field.class).or_default().push(index);
        }

        let votes = constructor_votes(&metadata.game_assembly(), functions, &fields, &fields_of_class);

        Self {
            fields,
            reference_by_offset,
            value_by_offset,
            block_pointer: block_pointer(&votes),
            value_base: value_base(&votes),
        }
    }

    pub fn is_block_pointer(&self, rva: u32) -> bool {
        self.block_pointer == Some(rva)
    }

    pub fn reference_field(&self, offset: u32) -> Option<usize> {
        self.reference_by_offset.get(&offset).copied()
    }

    pub fn value_field(&self, rva: u32) -> Option<usize> {
        let offset = rva.checked_sub(self.value_base?)?;

        self.value_by_offset.get(&offset).copied()
    }
}

fn static_fields(metadata: &Metadata, names: &CSharpNames, class: TypeId) -> Vec<StaticField> {
    metadata
        .type_definition(class)
        .fields
        .iter()
        .filter(|field| is_stored_static(field))
        .filter_map(|field| {
            Some(StaticField {
                class: class.index(),
                name: readable_name(&field.name).map(str::to_owned),
                field_class: reference_class(metadata, field.type_ref),
                is_value: is_value_type(metadata, field.type_ref)?,
                offset: field.offset,
                type_name: names.of(field.type_ref).to_owned(),
            })
        })
        .collect()
}

fn is_stored_static(field: &Field) -> bool {
    let attributes = field.attributes;

    attributes.is_static() && !attributes.is_literal() && !attributes.has_field_rva()
}

fn is_value_type(metadata: &Metadata, type_ref: TypeRefId) -> Option<bool> {
    let kind = metadata.type_ref_kind(type_ref)?;

    if kind.is_primitive_value() {
        return Some(true);
    }

    if matches!(
        kind,
        TypeRefKind::String | TypeRefKind::Object(_) | TypeRefKind::SzArray(_) | TypeRefKind::Array(_)
    ) {
        return Some(false);
    }

    let definition = definition_of(metadata, type_ref)?;

    Some(metadata.type_definition(definition).is_value_type)
}

fn unique_offsets(fields: &[StaticField], is_value: bool) -> HashMap<u32, usize> {
    let mut by_offset = HashMap::new();
    let mut repeated = Vec::new();

    for (index, field) in fields
        .iter()
        .enumerate()
        .filter(|(_, field)| field.is_value == is_value)
    {
        if by_offset.insert(field.offset, index).is_some() {
            repeated.push(field.offset);
        }
    }

    for offset in repeated {
        by_offset.remove(&offset);
    }

    by_offset
}

fn block_pointer(votes: &Votes) -> Option<u32> {
    votes
        .pointers
        .iter()
        .filter(|(_, (hits, total))| *hits >= MIN_VOTES && *hits as f64 >= *total as f64 * MIN_AGREEMENT)
        .max_by_key(|(pointer, (hits, _))| (*hits, std::cmp::Reverse(**pointer)))
        .map(|(pointer, _)| *pointer)
}

fn value_base(votes: &Votes) -> Option<u32> {
    votes
        .value_bases
        .iter()
        .filter(|(_, count)| **count >= MIN_VOTES)
        .max_by_key(|(base, count)| (**count, std::cmp::Reverse(**base)))
        .map(|(base, _)| *base)
}

fn constructor_votes(
    image: &Image<'_>,
    functions: &FunctionTable,
    fields: &[StaticField],
    fields_of_class: &HashMap<usize, Vec<usize>>,
) -> Votes {
    (0..functions.functions.len())
        .into_par_iter()
        .filter(|&index| functions.functions[index].name.ends_with(STATIC_CONSTRUCTOR_SUFFIX))
        .map(|index| {
            let mut votes = Votes::default();
            let class = functions.functions[index]
                .signature
                .as_ref()
                .map(|signature| signature.declaring_type);
            let own_fields: Vec<&StaticField> = class
                .and_then(|class| fields_of_class.get(&class))
                .into_iter()
                .flatten()
                .map(|&field| &fields[field])
                .collect();

            if !own_fields.is_empty() {
                vote_constructor(image, functions, index, &own_fields, &mut votes);
            }

            votes
        })
        .reduce(Votes::default, |mut left, right| {
            for (pointer, (hits, total)) in right.pointers {
                let entry = left.pointers.entry(pointer).or_default();
                entry.0 += hits;
                entry.1 += total;
            }
            for (base, count) in right.value_bases {
                *left.value_bases.entry(base).or_default() += count;
            }
            left
        })
}

/// `mov rcx, [pointer]; mov [rcx+offset], rax` and `mov byte ptr [base+offset], 1` in the static constructor of a
/// class with a static field at `offset`.
fn vote_constructor(
    image: &Image<'_>,
    functions: &FunctionTable,
    function_index: usize,
    own_fields: &[&StaticField],
    votes: &mut Votes,
) {
    let function = &functions.functions[function_index];
    let size = functions.size_of(function_index, MAX_CONSTRUCTOR_SIZE);
    let Some(code) = image.bytes_in_section(function.rva, size as usize) else {
        return;
    };

    let mut pointers: HashMap<Register, u32> = HashMap::new();
    let mut decoder = Decoder::with_ip(64, code, u64::from(function.rva), DecoderOptions::NONE);
    let mut instruction = Instruction::default();

    while decoder.can_decode() {
        decoder.decode_out(&mut instruction);

        if is_store(&instruction) {
            vote_store(&instruction, &pointers, own_fields, votes);
            continue;
        }

        if instruction.mnemonic() == Mnemonic::Call {
            pointers.clear();
            continue;
        }

        if instruction.op_count() == 0 || instruction.op0_kind() != OpKind::Register {
            continue;
        }

        let destination = instruction.op0_register().full_register();
        pointers.remove(&destination);

        let loads_pointer = instruction.mnemonic() == Mnemonic::Mov
            && instruction.is_ip_rel_memory_operand()
            && instruction.op0_register().is_gpr64();
        if loads_pointer && let Ok(pointer) = u32::try_from(instruction.ip_rel_memory_address()) {
            pointers.insert(destination, pointer);
        }
    }
}

fn vote_store(
    instruction: &Instruction,
    pointers: &HashMap<Register, u32>,
    own_fields: &[&StaticField],
    votes: &mut Votes,
) {
    if instruction.is_ip_rel_memory_operand() {
        let Ok(address) = u32::try_from(instruction.ip_rel_memory_address()) else {
            return;
        };

        for field in own_fields.iter().filter(|field| field.is_value) {
            if let Some(base) = address.checked_sub(field.offset) {
                *votes.value_bases.entry(base).or_default() += 1;
            }
        }
        return;
    }

    let Some(&pointer) = pointers.get(&instruction.memory_base().full_register()) else {
        return;
    };
    let offset = u32::try_from(instruction.memory_displacement64()).ok();
    let hits_own_field = own_fields
        .iter()
        .any(|field| !field.is_value && Some(field.offset) == offset);
    let entry = votes.pointers.entry(pointer).or_default();

    entry.0 += usize::from(hits_own_field);
    entry.1 += 1;
}

fn is_store(instruction: &Instruction) -> bool {
    instruction.mnemonic() == Mnemonic::Mov
        && instruction.op0_kind() == OpKind::Memory
        && instruction.memory_index() == Register::None
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{StaticField, Votes, unique_offsets, value_base};

    fn field(class: usize, offset: u32, is_value: bool) -> StaticField {
        StaticField {
            class,
            name: None,
            field_class: None,
            type_name: String::new(),
            is_value,
            offset,
        }
    }

    #[test]
    fn an_offset_two_fields_share_names_neither() {
        let fields = [
            field(0, 0x10, false),
            field(1, 0x18, false),
            field(2, 0x18, false),
            field(3, 0x18, true),
        ];

        assert_eq!(unique_offsets(&fields, false), HashMap::from([(0x10, 0)]));
        assert_eq!(unique_offsets(&fields, true), HashMap::from([(0x18, 3)]));
    }

    #[test]
    fn the_base_most_inline_stores_agree_on_wins() {
        let votes = Votes {
            pointers: HashMap::new(),
            value_bases: HashMap::from([(0x98B25D0, 40), (0x98B25D8, 12), (0x1000, 1)]),
        };

        assert_eq!(value_base(&votes), Some(0x98B25D0));
        assert_eq!(value_base(&Votes::default()), None);
    }
}
