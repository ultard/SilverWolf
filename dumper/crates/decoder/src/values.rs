use anyhow::{Context, Result, anyhow, bail};
use metadata::model::{TypeId, TypeRefKind};
use serde_json::{Map, Number, Value, json};

use crate::shape::{Primitive, Shape};
use crate::{Decoder, DynamicValueLookup};

const PRESENCE_BITS_PER_WORD: usize = 64;
/// The low bit of a `FixPoint` picks the scale: `ONE_STANDARD` is 2^33 and `ONE_EXTENDED`, for large values, 2^26.
const FIX_POINT_EXTENDED_FLAG: i64 = 1;
const FIX_POINT_ONE_STANDARD: f64 = 8_589_934_592.0;
const FIX_POINT_ONE_EXTENDED: f64 = 67_108_864.0;
const MAX_COLLECTION_LENGTH: usize = 1 << 24;
const SUBCLASS_KEY: &str = "$type";
/// The entry count of a dynamic value lookup sits in the low 16 bits of its first varint.
const DYNAMIC_VALUE_COUNT_MASK: u64 = 0xFFFF;

const DYNAMIC_INT: i64 = 0;
const DYNAMIC_FLOAT: i64 = 1;
const DYNAMIC_BOOL: i64 = 2;
const DYNAMIC_ARRAY: i64 = 3;
const DYNAMIC_MAP: i64 = 4;
const DYNAMIC_STRING: i64 = 5;

pub struct ValueReader<'d, 'a> {
    decoder: &'d Decoder<'a>,
    bytes: &'d [u8],
    position: usize,
}

impl<'d, 'a> ValueReader<'d, 'a> {
    pub fn new(decoder: &'d Decoder<'a>, bytes: &'d [u8]) -> Self {
        Self {
            decoder,
            bytes,
            position: 0,
        }
    }

    pub fn remaining(&self) -> usize {
        self.bytes.len() - self.position
    }

    pub fn read_rows(&mut self, row_type: TypeId) -> Result<Vec<Value>> {
        let count = self.read_length()?;

        (0..count)
            .map(|row| self.read_object(row_type).with_context(|| format!("row {row}")))
            .collect()
    }

    fn read_object(&mut self, type_id: TypeId) -> Result<Value> {
        let layout = self.decoder.layout(type_id);
        let layout = layout.as_ref().as_ref().map_err(|error| anyhow!("{error}"))?;

        let presence = if layout.has_presence_bits {
            (0..layout.presence_word_count)
                .map(|_| self.read_varint())
                .collect::<Result<Vec<_>>>()?
        } else {
            Vec::new()
        };
        let is_present = |position: usize| {
            presence.is_empty()
                || presence[position / PRESENCE_BITS_PER_WORD] >> (position % PRESENCE_BITS_PER_WORD) & 1 != 0
        };

        let mut object = Map::new();
        for (position, field) in layout.fields.iter().enumerate() {
            if !is_present(position) {
                continue;
            }

            let value = self
                .read_value(&field.shape)
                .with_context(|| format!("field {}", field.name))?;
            object.insert(field.name.clone(), value);
        }

        Ok(Value::Object(object))
    }

    fn read_value(&mut self, shape: &Shape) -> Result<Value> {
        match shape {
            Shape::Primitive(primitive) => self.read_primitive(*primitive),
            Shape::String => self.read_string().map(Value::String),
            Shape::Definition(type_id) => self.read_definition(*type_id),
            Shape::Array(element) => self.read_sequence(element),
            Shape::Generic { definition, arguments } => self.read_generic(*definition, arguments),
            Shape::Object | Shape::Unsupported => bail!("a field of this type is never serialised"),
        }
    }

    fn read_primitive(&mut self, primitive: Primitive) -> Result<Value> {
        let value = match primitive {
            Primitive::Bool => Value::Bool(self.read_byte()? != 0),
            Primitive::Byte => Value::from(self.read_byte()?),
            Primitive::SByte => Value::from(self.read_byte()? as i8),
            Primitive::UInt16 | Primitive::UInt32 | Primitive::UInt64 | Primitive::Char => {
                Value::from(self.read_varint()?)
            }
            Primitive::Int16 | Primitive::Int32 | Primitive::Int64 => Value::from(self.read_signed_varint()?),
            Primitive::Single => float_value(shortest_widening(f32::from_le_bytes(self.take_array()?))),
            Primitive::Double => float_value(f64::from_le_bytes(self.take_array()?)),
            Primitive::IntPtr | Primitive::UIntPtr => bail!("a pointer is never serialised"),
        };

        Ok(value)
    }

    pub fn read_definition(&mut self, type_id: TypeId) -> Result<Value> {
        let decoder = self.decoder;
        let definition = decoder.program.metadata.type_definition(type_id);

        if definition.is_enum {
            return self.read_enum(type_id);
        }

        if let Some(subclasses) = decoder.subclass_tags.subclasses(type_id) {
            return self.read_subclass(subclasses);
        }

        if let Some(lookup) = decoder
            .dynamic_value_lookup
            .as_ref()
            .filter(|lookup| lookup.type_id == type_id)
        {
            return self.read_dynamic_value_lookup(lookup);
        }

        match definition.name.as_str() {
            "TextID" => {
                let hash = self.read_signed_varint()?;
                let hash64 = self.read_varint()?;

                Ok(json!({ "hash": hash, "hash64": hash64 }))
            }
            "FixPoint" => self.read_fix_point(),
            "DynamicFloat" => self.read_dynamic_float(),
            "DynamicValue" => self.read_dynamic_value(),
            "JsonEnum" => self.read_json_enum(),
            _ => self.read_object(type_id),
        }
    }

    fn read_subclass(&mut self, subclasses: &[Option<TypeId>]) -> Result<Value> {
        let tag = usize::try_from(self.read_varint()?)?;
        let subclass = subclasses
            .get(tag)
            .copied()
            .flatten()
            .with_context(|| format!("no subclass has tag {tag}"))?;

        let mut object = self.read_object(subclass)?;
        if let Value::Object(fields) = &mut object {
            fields.shift_insert(
                0,
                SUBCLASS_KEY.to_owned(),
                Value::String(self.decoder.program.metadata.full_name(subclass)),
            );
        }

        Ok(object)
    }

    fn read_fix_point(&mut self) -> Result<Value> {
        Ok(float_value(fix_point_value(self.read_signed_varint()?)))
    }

    fn read_dynamic_float(&mut self) -> Result<Value> {
        let is_dynamic = self.read_byte()? != 0;
        if !is_dynamic {
            return self.read_fix_point();
        }

        let op_code_count = self.read_byte()?;
        let op_codes: Vec<u8> = (0..op_code_count).map(|_| self.read_byte()).collect::<Result<_>>()?;
        let fixed_value_count = self.read_byte()?;
        let fixed_values: Vec<Value> = (0..fixed_value_count)
            .map(|_| self.read_fix_point())
            .collect::<Result<_>>()?;
        let dynamic_hash_count = self.read_byte()?;
        let dynamic_hashes: Vec<i64> = (0..dynamic_hash_count)
            .map(|_| self.read_signed_varint())
            .collect::<Result<_>>()?;

        Ok(json!({
            "PostfixExpr": {
                "OpCodes": op_codes,
                "FixedValues": fixed_values,
                "DynamicHashes": dynamic_hashes,
            }
        }))
    }

    fn read_dynamic_value(&mut self) -> Result<Value> {
        match self.read_signed_varint()? {
            DYNAMIC_INT => Ok(Value::from(self.read_signed_varint()?)),
            DYNAMIC_FLOAT => Ok(float_value(f64::from_le_bytes(self.take_array()?))),
            DYNAMIC_BOOL => Ok(Value::Bool(self.read_byte()? != 0)),
            DYNAMIC_ARRAY => {
                let length = self.read_length()?;

                (0..length)
                    .map(|_| self.read_dynamic_value())
                    .collect::<Result<Vec<_>>>()
                    .map(Value::Array)
            }
            DYNAMIC_MAP => {
                let length = self.read_length()?;

                (0..length)
                    .map(|_| Ok((map_key(self.read_dynamic_value()?), self.read_dynamic_value()?)))
                    .collect::<Result<Map<_, _>>>()
                    .map(Value::Object)
            }
            DYNAMIC_STRING => self.read_string().map(Value::String),
            _ => Ok(Value::Null),
        }
    }

    fn read_dynamic_value_lookup(&mut self, lookup: &DynamicValueLookup) -> Result<Value> {
        let count = self.read_varint()? & DYNAMIC_VALUE_COUNT_MASK;

        let mut entries = Map::new();
        for _ in 0..count {
            let hash = self.read_signed_varint()?;
            let entry = self
                .read_lookup_entry(lookup)
                .with_context(|| format!("entry {hash}"))?;

            entries.insert(hash.to_string(), entry);
        }

        Ok(Value::Object(entries))
    }

    fn read_lookup_entry(&mut self, lookup: &DynamicValueLookup) -> Result<Value> {
        let is_dynamic = self.read_byte()? != 0;
        let mut entry = Map::new();

        if is_dynamic {
            let is_task = self.read_byte()? != 0;
            if is_task {
                entry.insert("Task".to_owned(), self.read_definition(lookup.task)?);
            } else {
                entry.insert("Value".to_owned(), self.read_dynamic_float()?);
            }

            let has_range = self.read_byte()? != 0;
            let has_adsorption = self.read_byte()? != 0;
            if has_range {
                entry.insert("Min".to_owned(), self.read_dynamic_float()?);
                entry.insert("Max".to_owned(), self.read_dynamic_float()?);
            }

            if has_adsorption {
                entry.insert(
                    "Adsorption".to_owned(),
                    self.read_definition(lookup.property_adsorption)?,
                );
            }
        } else {
            entry.insert("Value".to_owned(), self.read_fix_point()?);

            let has_range = self.read_byte()? != 0;
            if has_range {
                entry.insert("Min".to_owned(), self.read_fix_point()?);
                entry.insert("Max".to_owned(), self.read_fix_point()?);
            }
        }

        entry.insert("ReadInfo".to_owned(), self.read_lookup_read_info(lookup)?);

        Ok(Value::Object(entry))
    }

    fn read_lookup_read_info(&mut self, lookup: &DynamicValueLookup) -> Result<Value> {
        let read_type = self.read_byte()?;

        let mut read_info = Map::new();
        read_info.insert(
            "Type".to_owned(),
            self.enum_value(lookup.read_type, i64::from(read_type)),
        );
        if read_type != 0 {
            read_info.insert("Key".to_owned(), Value::String(self.read_string()?));
            read_info.insert("Index".to_owned(), Value::from(self.read_signed_varint()?));
        }

        Ok(Value::Object(read_info))
    }

    fn read_json_enum(&mut self) -> Result<Value> {
        let category = self.read_signed_varint()?;
        let value = self.read_signed_varint()?;
        let category = match self.decoder.json_enum_category {
            Some(type_id) => self.enum_value(type_id, category),
            None => Value::from(category),
        };

        Ok(json!({ "category": category, "value": value }))
    }

    fn read_enum(&mut self, type_id: TypeId) -> Result<Value> {
        let is_signed = self.decoder.enum_type(type_id).is_signed;
        let value = if is_signed {
            self.read_signed_varint()?
        } else {
            self.read_varint()? as i64
        };

        Ok(self.enum_value(type_id, value))
    }

    fn enum_value(&self, type_id: TypeId, value: i64) -> Value {
        match self.decoder.enum_type(type_id).name_by_value.get(&value) {
            Some(name) => Value::String(name.clone()),
            None => Value::from(value),
        }
    }

    fn read_generic(&mut self, definition: TypeId, arguments: &[Shape]) -> Result<Value> {
        let name = &self.decoder.program.metadata.type_definition(definition).name;

        match (name.split('`').next().unwrap_or(name), arguments) {
            ("List" | "PooledList" | "LinkedList" | "HashSet", [element]) => self.read_sequence(element),
            ("Dictionary", [key, value]) => self.read_map(key, value),
            _ => bail!("no reader for the generic type {name}"),
        }
    }

    fn read_sequence(&mut self, element: &Shape) -> Result<Value> {
        let length = self.read_length()?;

        (0..length)
            .map(|_| self.read_value(element))
            .collect::<Result<Vec<_>>>()
            .map(Value::Array)
    }

    fn read_map(&mut self, key: &Shape, value: &Shape) -> Result<Value> {
        let length = self.read_length()?;

        let mut map = Map::new();
        for _ in 0..length {
            let key = map_key(self.read_value(key)?);
            let value = self.read_value(value).with_context(|| format!("entry {key}"))?;
            map.insert(key, value);
        }

        Ok(Value::Object(map))
    }

    fn read_string(&mut self) -> Result<String> {
        let length = usize::try_from(self.read_varint()?)?;
        if length > MAX_COLLECTION_LENGTH {
            bail!("a string of {length} bytes");
        }

        Ok(String::from_utf8_lossy(self.take(length)?).into_owned())
    }

    fn read_length(&mut self) -> Result<usize> {
        let length = usize::try_from(self.read_signed_varint()?).context("a negative length")?;
        if length > MAX_COLLECTION_LENGTH {
            bail!("a length of {length}");
        }

        Ok(length)
    }

    fn read_signed_varint(&mut self) -> Result<i64> {
        let raw = self.read_varint()?;

        Ok((raw >> 1) as i64 ^ -((raw & 1) as i64))
    }

    fn read_varint(&mut self) -> Result<u64> {
        let mut value = 0u64;

        for shift in (0..64).step_by(7) {
            let byte = self.read_byte()?;
            value |= u64::from(byte & 0x7f) << shift;

            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }

        bail!("a varint longer than ten bytes at {}", self.position)
    }

    fn read_byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn take_array<const LENGTH: usize>(&mut self) -> Result<[u8; LENGTH]> {
        Ok(self.take(LENGTH)?.try_into()?)
    }

    fn take(&mut self, length: usize) -> Result<&'d [u8]> {
        let end = self.position + length;
        let taken = self
            .bytes
            .get(self.position..end)
            .with_context(|| format!("the data ends at {} inside a value", self.bytes.len()))?;
        self.position = end;

        Ok(taken)
    }
}

pub fn is_signed_enum(kind: Option<TypeRefKind>) -> bool {
    matches!(
        kind,
        Some(TypeRefKind::SByte | TypeRefKind::Int16 | TypeRefKind::Int32 | TypeRefKind::Int64)
    )
}

fn fix_point_value(raw: i64) -> f64 {
    match raw & FIX_POINT_EXTENDED_FLAG {
        0 => raw as f64 / FIX_POINT_ONE_STANDARD,
        _ => (raw & !FIX_POINT_EXTENDED_FLAG) as f64 / FIX_POINT_ONE_EXTENDED,
    }
}

fn map_key(key: Value) -> String {
    match key {
        Value::String(text) => text,
        Value::Number(number) => match number.as_f64() {
            Some(float) if number.is_f64() && float.fract() == 0.0 => format!("{float:.0}"),
            _ => number.to_string(),
        },
        other => other.to_string(),
    }
}

fn shortest_widening(single: f32) -> f64 {
    single.to_string().parse().unwrap_or(f64::from(single))
}

fn float_value(value: f64) -> Value {
    if let Some(number) = Number::from_f64(value) {
        return Value::Number(number);
    }

    let text = match value {
        f64::INFINITY => "Infinity",
        f64::NEG_INFINITY => "-Infinity",
        _ => "NaN",
    };

    Value::String(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{fix_point_value, map_key, shortest_widening};
    use serde_json::json;

    #[test]
    fn fix_points_pick_their_scale_by_the_low_bit() {
        assert_eq!(fix_point_value(8_589_934_592), 1.0);
        assert_eq!(fix_point_value(67_108_864 * 3 + 1), 3.0);
    }

    #[test]
    fn whole_float_keys_read_like_integers() {
        assert_eq!(map_key(json!(2.0)), "2");
        assert_eq!(map_key(json!(2.5)), "2.5");
        assert_eq!(map_key(json!("a")), "a");
    }

    #[test]
    fn singles_keep_their_short_form() {
        assert_eq!(shortest_widening(0.36), 0.36);
    }
}
