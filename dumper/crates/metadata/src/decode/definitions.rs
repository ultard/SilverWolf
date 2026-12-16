use std::collections::HashMap;

use anyhow::{Context, Result};
use rayon::prelude::*;

use super::Source;
use crate::decrypt::tables::{self, FieldKey, RawTypeDefinition};
use crate::model::{
    Constant, Event, Field, FieldAttributes, GenericContainer, Image, ImageId, MethodId, Property, TypeAttributes,
    TypeDefinition, TypeId, TypeRef, TypeRefId, TypeRefKind,
};

const NO_METHODS: u32 = u32::MAX;
const NO_ACCESSOR: u16 = u16::MAX;
const NO_GENERIC_CONTAINER: u16 = u16::MAX;

const VALUE_TYPE_BIT: u32 = 0x1;
const ENUM_BIT: u32 = 0x2;

const INDEX_ENTRY_SIZE: usize = 4;
const DEFAULT_VALUE_ENTRY_SIZE: usize = 12;
const MAX_FIELD_INDEX: i32 = 10_000_000;

const FIELD_OFFSET_GROUP_SIZE: usize = 12;
const FIELD_OFFSET_START: usize = 8;
const FIELD_OFFSET_MASK: u32 = 0xFF_FFFF;

pub(super) fn images(source: &Source<'_>) -> Result<Vec<Image>> {
    (0..source.header.image_count)
        .map(|index| {
            let entry = source.startup_entry("image", source.header.images, index, tables::IMAGE_SIZE)?;
            let raw = tables::decode_image(entry, index);

            Ok(Image {
                name: source.string(raw.name)?,
                types: raw.type_start..raw.type_start + raw.type_count,
            })
        })
        .collect()
}

pub(super) fn types(source: &Source<'_>, images: &[Image], type_refs: &[TypeRef]) -> Result<Vec<TypeDefinition>> {
    let image_of_type = image_of_type(images);
    let default_values = default_values(source, type_refs.len());

    let decoded = (0..image_of_type.len() as u32)
        .into_par_iter()
        .map(|index| {
            let image = image_of_type[index as usize];

            decode_type(source, type_refs, &default_values, index, ImageId(image))
        })
        .collect::<Result<Vec<_>>>()?;

    let (mut types, nested_ranges): (Vec<_>, Vec<_>) = decoded.into_iter().unzip();

    for (declaring, nested_range) in nested_ranges.into_iter().enumerate() {
        for position in nested_range {
            let nested = nested_type(source, position)?;

            if let Some(nested_type) = types.get_mut(nested as usize) {
                nested_type.declaring_type = Some(TypeId(declaring as u32));
            }
        }
    }

    Ok(types)
}

fn image_of_type(images: &[Image]) -> Vec<u32> {
    let type_count = images.iter().map(|image| image.types.end).max().unwrap_or(0);
    let mut image_of_type = vec![0; type_count as usize];

    for (image_index, image) in images.iter().enumerate() {
        image_of_type[image.types.start as usize..image.types.end as usize].fill(image_index as u32);
    }

    image_of_type
}

fn nested_type(source: &Source<'_>, position: u32) -> Result<u32> {
    let entry = source.payload_entry("nested type", source.header.nested_types, position, INDEX_ENTRY_SIZE)?;

    Ok(entry.u32(0))
}

fn decode_type(
    source: &Source<'_>,
    type_refs: &[TypeRef],
    default_values: &HashMap<u32, DefaultValue>,
    index: u32,
    image: ImageId,
) -> Result<(TypeDefinition, std::ops::Range<u32>)> {
    let entry = source.payload_entry(
        "type definition",
        source.header.type_definitions,
        index,
        tables::TYPE_DEFINITION_SIZE,
    )?;

    let raw = tables::decode_type_definition(entry);
    let method_start = (raw.method_start != NO_METHODS).then_some(raw.method_start);
    let methods = method_start.map_or(0..0, |start| start..start + raw.method_count);

    let fields = (0..raw.field_count)
        .map(|local_index| decode_field(source, type_refs, default_values, &raw, index, local_index))
        .collect::<Result<Vec<_>>>()?;

    let properties = (0..raw.property_count)
        .map(|local_index| decode_property(source, raw.property_start + local_index, method_start))
        .collect::<Result<Vec<_>>>()?;

    let events = (0..raw.event_count)
        .map(|local_index| decode_event(source, raw.event_start + local_index, method_start))
        .collect::<Result<Vec<_>>>()?;

    let definition = TypeDefinition {
        namespace: source.string(raw.namespace)?,
        name: source.string(raw.name)?,
        image,
        attributes: TypeAttributes(raw.flags),
        is_value_type: raw.bitfield & VALUE_TYPE_BIT != 0,
        is_enum: raw.bitfield & ENUM_BIT != 0,
        parent: raw.parent.map(TypeRefId),
        declaring_type: None,
        interfaces: interfaces(source, &raw)?,
        generic_container: generic_container(source, raw.generic_container),
        first_field: raw.field_start,
        fields,
        methods,
        first_property: raw.property_start,
        properties,
        first_event: raw.event_start,
        events,
    };

    let nested_types = match raw.nested_type_count {
        0 => 0..0,
        count => raw.nested_type_start..raw.nested_type_start + count,
    };

    Ok((definition, nested_types))
}

fn interfaces(source: &Source<'_>, raw: &RawTypeDefinition) -> Result<Vec<TypeRefId>> {
    let mut interfaces = Vec::with_capacity(raw.interface_count as usize);

    for position in raw.interface_start..raw.interface_start + raw.interface_count {
        let entry = source.payload_entry("interface", source.header.interfaces, position, INDEX_ENTRY_SIZE)?;
        let type_ref = entry.u32(0) as i32;

        if type_ref >= 0 {
            interfaces.push(TypeRefId(type_ref as u32));
        }
    }

    Ok(interfaces)
}

fn generic_container(source: &Source<'_>, index: u16) -> Option<GenericContainer> {
    if index == NO_GENERIC_CONTAINER {
        return None;
    }

    let index = u32::from(index);
    let entry = source
        .payload_entry(
            "generic container",
            source.header.generic_containers,
            index,
            tables::GENERIC_CONTAINER_SIZE,
        )
        .ok()?;
    let raw = tables::decode_generic_container(entry, index);

    Some(GenericContainer {
        parameter_start: raw.parameter_start,
        parameter_count: raw.parameter_count,
    })
}

fn decode_field(
    source: &Source<'_>,
    type_refs: &[TypeRef],
    default_values: &HashMap<u32, DefaultValue>,
    raw_type: &RawTypeDefinition,
    type_index: u32,
    local_index: u32,
) -> Result<Field> {
    let field_index = raw_type.field_start + local_index;
    let entry = source.payload_entry("field", source.header.fields, field_index, tables::FIELD_SIZE)?;
    let key = FieldKey {
        seed: raw_type.field_key_seed,
        local_index,
    };

    let raw = tables::decode_field(entry, key);
    let field_type = type_refs
        .get(raw.type_ref as usize)
        .with_context(|| format!("Il2CppType {} lies outside GameAssembly.dll", raw.type_ref))?;

    let attributes = FieldAttributes(field_type.attributes);
    let constant = default_values
        .get(&field_index)
        .filter(|_| attributes.is_literal())
        .and_then(|value| constant(source, type_refs, value));

    Ok(Field {
        name: source.string(raw.name)?,
        type_ref: TypeRefId(raw.type_ref),
        attributes,
        offset: field_offset(source, type_index, local_index).unwrap_or(0),
        constant,
    })
}

fn field_offset(source: &Source<'_>, type_index: u32, local_index: u32) -> Option<u32> {
    let header = &source.header;
    let selector = source.payload_u32(header.field_offset_map as usize + type_index as usize * 4)? as i32;

    if selector < 0 {
        return Some(0);
    }

    let group = header.field_offset_groups as usize + selector as usize * FIELD_OFFSET_GROUP_SIZE;
    let first_offset = source.payload_u32(group + FIELD_OFFSET_START)?;
    let position = (first_offset + local_index) as usize;

    Some(source.payload_u32(header.field_offsets as usize + position * 4)? & FIELD_OFFSET_MASK)
}

fn decode_property(source: &Source<'_>, index: u32, method_start: Option<u32>) -> Result<Property> {
    let entry = source.payload_entry("property", source.header.properties, index, tables::PROPERTY_SIZE)?;
    let raw = tables::decode_property(entry, index);

    Ok(Property {
        name: source.string(raw.name)?,
        has_getter: raw.getter != NO_ACCESSOR,
        has_setter: raw.setter != NO_ACCESSOR,
        getter: accessor(method_start, raw.getter),
        setter: accessor(method_start, raw.setter),
    })
}

fn decode_event(source: &Source<'_>, index: u32, method_start: Option<u32>) -> Result<Event> {
    let entry = source.payload_entry("event", source.header.events, index, tables::EVENT_SIZE)?;
    let raw = tables::decode_event(entry, index);

    Ok(Event {
        name: source.string(raw.name)?,
        type_ref: (raw.type_ref >= 0).then_some(TypeRefId(raw.type_ref as u32)),
        add: accessor(method_start, raw.add),
        remove: accessor(method_start, raw.remove),
        raise: accessor(method_start, raw.raise),
    })
}

fn accessor(method_start: Option<u32>, local_index: u16) -> Option<MethodId> {
    let method_start = method_start.filter(|_| local_index != NO_ACCESSOR)?;

    Some(MethodId(method_start + u32::from(local_index)))
}

#[derive(Debug, Clone, Copy)]
struct DefaultValue {
    type_ref: u32,
    data: u32,
}

/// The table has no stored length: it ends at the first entry whose indices are out of range.
fn default_values(source: &Source<'_>, type_ref_count: usize) -> HashMap<u32, DefaultValue> {
    let start = source.header.field_default_values as usize;
    let mut values = HashMap::new();

    for index in 0.. {
        let entry_offset = start + index * DEFAULT_VALUE_ENTRY_SIZE;
        let Some(entry) = source.payload_bytes(entry_offset, DEFAULT_VALUE_ENTRY_SIZE) else {
            break;
        };
        let read = |offset: usize| {
            i32::from_le_bytes([entry[offset], entry[offset + 1], entry[offset + 2], entry[offset + 3]])
        };
        let (type_ref, data, field) = (read(0), read(4), read(8));
        let is_plausible =
            (0..=MAX_FIELD_INDEX).contains(&field) && type_ref >= 0 && type_ref as usize <= type_ref_count;

        if !is_plausible {
            break;
        }

        values.insert(
            field as u32,
            DefaultValue {
                type_ref: type_ref as u32,
                data: data as u32,
            },
        );
    }

    values
}

fn constant(source: &Source<'_>, type_refs: &[TypeRef], value: &DefaultValue) -> Option<Constant> {
    let kind = type_refs.get(value.type_ref as usize)?.kind;
    let offset = source.header.default_value_data as usize + value.data as usize;
    let bytes = |length: usize| source.payload_bytes(offset, length);
    let integer = |length: usize| {
        let mut buffer = [0u8; 8];

        buffer[..length].copy_from_slice(bytes(length)?);

        Some(u64::from_le_bytes(buffer))
    };
    let constant = match kind {
        TypeRefKind::Boolean | TypeRefKind::Byte => Constant::Integer(i128::from(integer(1)? as u8)),
        TypeRefKind::SByte => Constant::Integer(i128::from(integer(1)? as u8 as i8)),
        TypeRefKind::Char | TypeRefKind::UInt16 => Constant::Integer(i128::from(integer(2)? as u16)),
        TypeRefKind::Int16 => Constant::Integer(i128::from(integer(2)? as u16 as i16)),
        TypeRefKind::UInt32 => Constant::Integer(i128::from(integer(4)? as u32)),
        TypeRefKind::Int64 => Constant::Integer(i128::from(integer(8)? as i64)),
        TypeRefKind::UInt64 => Constant::Integer(i128::from(integer(8)?)),
        TypeRefKind::Single => Constant::Single(f32::from_bits(integer(4)? as u32)),
        TypeRefKind::Double => Constant::Double(f64::from_bits(integer(8)?)),
        TypeRefKind::String => Constant::String(string_constant(source, offset)?),
        TypeRefKind::Int32
        | TypeRefKind::ValueType(_)
        | TypeRefKind::Class(_)
        | TypeRefKind::GenericInstance(_)
        | TypeRefKind::Object(_)
        | TypeRefKind::SzArray(_) => Constant::Integer(i128::from(integer(4)? as u32 as i32)),
        _ => return None,
    };

    Some(constant)
}

fn string_constant(source: &Source<'_>, offset: usize) -> Option<String> {
    let length = (source.payload_u32(offset)? as i32).max(0) as usize;
    let bytes = source.payload_bytes(offset + 4, length).unwrap_or_default();

    Some(String::from_utf8_lossy(bytes).into_owned())
}
