use anyhow::{Context, Result};
use rayon::prelude::*;

use pe::Image;

use super::Source;
use crate::decrypt::registration;
use crate::model::{TypeRef, TypeRefFormat, TypeRefKind};

const FORMAT_PROBE: u32 = 16;
const MAX_GAP: u32 = 64;
const MAX_ENTRIES: u32 = 8_000_000;
const BY_REF_BIT: u8 = 0x40;

pub(super) struct TypeRefTable {
    pub rva: u32,
    pub format: TypeRefFormat,
    pub entries: Vec<TypeRef>,
}

pub(super) fn decode(source: &Source<'_>, metadata_registration: u32) -> Result<TypeRefTable> {
    let image = source.image;
    let rva = source.pointer(
        "Il2CppMetadataRegistration.types",
        metadata_registration + registration::TYPE_REFS,
    )?;
    let format = detect_format(image, rva);
    let count = table_length(image, rva, format);
    let entries = (0..count)
        .into_par_iter()
        .map(|index| {
            decode_entry(image, rva, format, index)
                .with_context(|| format!("Il2CppType {index} lies outside GameAssembly.dll"))
        })
        .collect::<Result<Vec<_>>>()?;

    Ok(TypeRefTable { rva, format, entries })
}

pub(super) fn entry_index(image: &Image<'_>, table_rva: u32, format: TypeRefFormat, va: u64) -> Option<u32> {
    let offset = image.rva_of(va)?.checked_sub(table_rva)?;
    let stride = format.stride();

    offset.is_multiple_of(stride).then_some(offset / stride)
}

fn kind_offset(format: TypeRefFormat) -> u32 {
    match format {
        TypeRefFormat::Packed => 6,
        TypeRefFormat::Pointer => 10,
    }
}

fn is_valid_kind(byte: u8) -> bool {
    matches!(byte, 0x01..=0x1F)
}

fn has_valid_kind(image: &Image<'_>, table_rva: u32, format: TypeRefFormat, index: u32) -> bool {
    let kind_rva = table_rva + index * format.stride() + kind_offset(format);

    image.read_u8(kind_rva).is_some_and(is_valid_kind)
}

fn detect_format(image: &Image<'_>, table_rva: u32) -> TypeRefFormat {
    let votes = |format| {
        (0..FORMAT_PROBE)
            .filter(|&index| has_valid_kind(image, table_rva, format, index))
            .count()
    };

    if votes(TypeRefFormat::Pointer) >= votes(TypeRefFormat::Packed) {
        TypeRefFormat::Pointer
    } else {
        TypeRefFormat::Packed
    }
}

/// The table has no stored length: it ends where entries stop carrying a valid kind.
fn table_length(image: &Image<'_>, table_rva: u32, format: TypeRefFormat) -> u32 {
    let mut length = 0;
    let mut gap = 0;

    for index in 0..MAX_ENTRIES {
        if has_valid_kind(image, table_rva, format, index) {
            length = index + 1;
            gap = 0;
            continue;
        }

        gap += 1;

        if gap > MAX_GAP {
            break;
        }
    }

    length
}

fn decode_entry(image: &Image<'_>, table_rva: u32, format: TypeRefFormat, index: u32) -> Option<TypeRef> {
    let rva = table_rva + index * format.stride();

    match format {
        TypeRefFormat::Packed => {
            let raw = image.read_u64(rva)?;

            Some(type_ref(raw as u32, (raw >> 32) as u32))
        }
        TypeRefFormat::Pointer => decode_pointer_entry(image, table_rva, rva, true),
    }
}

/// A pointer-format entry whose data points at another table entry stores that entry's index; data pointing
/// elsewhere is read through once.
fn decode_pointer_entry(image: &Image<'_>, table_rva: u32, rva: u32, can_follow: bool) -> Option<TypeRef> {
    let raw_data = image.read_u64(rva)?;
    let bits = image.read_u32(rva + 8)?;
    let Some(target) = image.rva_of(raw_data) else {
        return Some(type_ref(raw_data as u32, bits));
    };
    let table_offset = target.checked_sub(table_rva).filter(|offset| offset.is_multiple_of(16));

    match table_offset {
        Some(offset) => Some(type_ref(offset / 16, bits)),
        None if can_follow => decode_pointer_entry(image, table_rva, target, false),
        None => Some(type_ref(raw_data as u32, bits)),
    }
}

/// `bits` packs `attributes: u16, kind: u8, flags: u8`.
fn type_ref(data: u32, bits: u32) -> TypeRef {
    let flags = (bits >> 24) as u8;

    TypeRef {
        kind: TypeRefKind::from_raw((bits >> 16) as u8, data),
        attributes: bits as u16,
        is_by_ref: flags & BY_REF_BIT != 0,
    }
}
