use std::collections::{BTreeSet, HashMap};

use session::{Direction, Packet};

use protocol::wire::{self, WireField, WireValue};

use crate::reported_schema::{FieldShape, FieldValue, ReportedSchema};

const MAX_DISTINCT_NUMBERS: usize = 4096;
const MAX_DISTINCT_TEXTS: usize = 32;
const MAX_DEPTH: usize = 64;
const MAP_KEY_NUMBER: u64 = 1;
const MAP_VALUE_NUMBER: u64 = 2;

pub type FieldKey = (usize, u32);

#[derive(Default)]
pub struct FieldObservation {
    pub occurrences: usize,
    pub wire_types: u8,
    pub numbers: BTreeSet<u64>,
    pub texts: BTreeSet<String>,
}

#[derive(Default)]
pub struct MessageSighting {
    pub sent: usize,
    pub received: usize,
}

#[derive(Default)]
pub struct Observations {
    pub fields: HashMap<FieldKey, FieldObservation>,
    pub commands: HashMap<usize, MessageSighting>,
    pub packets: usize,
    pub packets_without_message: usize,
}

impl Observations {
    pub fn collect(schema: &ReportedSchema, packets: &[Packet]) -> Self {
        let mut observations = Self {
            packets: packets.len(),
            ..Self::default()
        };

        for packet in packets {
            let Some(message) = schema.message_by_cmd_id(packet.cmd_id) else {
                observations.packets_without_message += 1;
                continue;
            };

            let sighting = observations.commands.entry(message).or_default();

            match packet.direction {
                Direction::Out => sighting.sent += 1,
                Direction::In => sighting.received += 1,
            }

            observations.walk_message(schema, message, &packet.body, 0);
        }

        observations
    }

    fn walk_message(&mut self, schema: &ReportedSchema, message: usize, bytes: &[u8], depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        let Some(wire_fields) = wire::parse(bytes) else { return };

        for wire_field in wire_fields {
            self.record_field(schema, message, &wire_field, depth);
        }
    }

    fn record_field(&mut self, schema: &ReportedSchema, message: usize, wire_field: &WireField, depth: usize) {
        let Ok(number) = u32::try_from(wire_field.number) else {
            return;
        };
        let Some(field) = schema.field(message, number) else {
            return;
        };
        let key = (message, number);

        let observation = self.fields.entry(key).or_default();
        observation.occurrences += 1;
        observation.wire_types |= 1 << wire_type(&wire_field.value);

        match (schema.field_shape(field), &wire_field.value) {
            (FieldShape::Single(value) | FieldShape::Repeated(value), wire_value) => {
                self.record_value(schema, key, value, wire_value, depth);
            }
            (FieldShape::Map(key_type, value_type), WireValue::Bytes(entry)) => {
                self.record_map_entry(schema, key, (key_type, value_type), entry, depth);
            }
            (FieldShape::Map(..), _) => {}
        }
    }

    fn record_value(
        &mut self,
        schema: &ReportedSchema,
        key: FieldKey,
        value: FieldValue,
        wire_value: &WireValue,
        depth: usize,
    ) {
        match (value, wire_value) {
            (FieldValue::Message(message), WireValue::Bytes(bytes)) => {
                self.walk_message(schema, message, bytes, depth + 1);
            }
            (FieldValue::Scalar("string"), WireValue::Bytes(bytes)) => self.record_text(key, bytes),
            (FieldValue::Scalar("ByteString" | "byte[]" | "float" | "double"), _) => {}
            (_, WireValue::Bytes(packed)) => self.record_numbers(key, packed_varints(packed)),
            (_, WireValue::Varint(number) | WireValue::Fixed64(number)) => self.record_numbers(key, [*number]),
            (_, WireValue::Fixed32(number)) => self.record_numbers(key, [u64::from(*number)]),
        }
    }

    /// A map entry is a nested message with the key as field 1 and the value as field 2. Numeric keys are recorded as
    /// the field's own values, since game maps are mostly keyed by an id.
    fn record_map_entry(
        &mut self,
        schema: &ReportedSchema,
        key: FieldKey,
        (key_type, value_type): (FieldValue, FieldValue),
        entry: &[u8],
        depth: usize,
    ) {
        let Some(entry_fields) = wire::parse(entry) else { return };
        let is_message_value = matches!(value_type, FieldValue::Message(_));

        for entry_field in entry_fields {
            match entry_field.number {
                MAP_KEY_NUMBER => self.record_value(schema, key, key_type, &entry_field.value, depth),
                MAP_VALUE_NUMBER if is_message_value => {
                    self.record_value(schema, key, value_type, &entry_field.value, depth);
                }
                _ => {}
            }
        }
    }

    fn record_text(&mut self, key: FieldKey, bytes: &[u8]) {
        let observation = self.fields.entry(key).or_default();

        if observation.texts.len() < MAX_DISTINCT_TEXTS {
            observation.texts.insert(String::from_utf8_lossy(bytes).into_owned());
        }
    }

    fn record_numbers(&mut self, key: FieldKey, numbers: impl IntoIterator<Item = u64>) {
        let observation = self.fields.entry(key).or_default();

        for number in numbers {
            if observation.numbers.len() >= MAX_DISTINCT_NUMBERS {
                return;
            }

            observation.numbers.insert(number);
        }
    }
}

fn wire_type(value: &WireValue) -> u8 {
    match value {
        WireValue::Varint(_) => 0,
        WireValue::Fixed64(_) => 1,
        WireValue::Bytes(_) => 2,
        WireValue::Fixed32(_) => 5,
    }
}

fn packed_varints(mut bytes: &[u8]) -> Vec<u64> {
    let mut numbers = Vec::new();

    while let Some(number) = wire::read_varint(&mut bytes) {
        numbers.push(number);
    }

    numbers
}
