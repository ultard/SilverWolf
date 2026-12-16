use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use protocol::is_obfuscated_name;

use protocol::{ProtoMessage, ProtoSchema, ProtoType};

use crate::observations::FieldKey;
use crate::reported_schema::{FieldShape, FieldValue, ReportedSchema};

pub struct Reference {
    pub label: String,
    pub schema: ProtoSchema,
}

#[derive(Default)]
pub struct ReferenceVotes {
    pub messages: HashMap<usize, BTreeMap<String, BTreeSet<String>>>,
    pub fields: HashMap<FieldKey, BTreeMap<String, BTreeSet<String>>>,
}

impl ReferenceVotes {
    pub fn collect(schema: &ReportedSchema, references: &[Reference]) -> Self {
        let mut matches: Vec<BTreeMap<usize, usize>> = references
            .iter()
            .map(|reference| direct_matches(schema, &reference.schema))
            .collect();

        let known_names = readable_names(references, &matches);

        for (reference, found) in references.iter().zip(&mut matches) {
            add_named_matches(&reference.schema, &known_names, found);
            propagate_through_field_types(schema, &reference.schema, found);
        }

        let mut votes = Self::default();

        for (reference, found) in references.iter().zip(&matches) {
            votes.add_reference(schema, reference, found);
        }

        votes
    }

    pub fn consensus_names<'a>(
        &'a self,
        schema: &ReportedSchema<'a>,
        min_references: usize,
    ) -> HashMap<&'a str, &'a str> {
        let mut votes_by_client_name: HashMap<&str, BTreeMap<&str, BTreeSet<&str>>> = HashMap::new();

        for (&(message, number), votes) in &self.fields {
            let Some(field) = schema.field(message, number) else {
                continue;
            };

            let merged = votes_by_client_name.entry(&field.name).or_default();

            for (name, labels) in votes {
                merged
                    .entry(name)
                    .or_default()
                    .extend(labels.iter().map(String::as_str));
            }
        }

        votes_by_client_name
            .into_iter()
            .filter(|(client_name, _)| is_obfuscated_name(client_name))
            .filter_map(|(client_name, votes)| unanimous_name(&votes, min_references).map(|name| (client_name, name)))
            .collect()
    }

    fn add_reference(&mut self, schema: &ReportedSchema, reference: &Reference, found: &BTreeMap<usize, usize>) {
        let enum_names: HashSet<&str> = reference
            .schema
            .enums
            .iter()
            .map(|proto_enum| proto_enum.name.as_str())
            .collect();

        for (&reference_index, &message) in found {
            let reference_message = &reference.schema.messages[reference_index];

            if !is_obfuscated_name(&reference_message.name) {
                self.messages
                    .entry(message)
                    .or_default()
                    .entry(reference_message.name.clone())
                    .or_default()
                    .insert(reference.label.clone());
            }

            for (number, name) in field_names(schema, &enum_names, reference_message, message) {
                self.fields
                    .entry((message, number))
                    .or_default()
                    .entry(name.to_owned())
                    .or_default()
                    .insert(reference.label.clone());
            }
        }
    }
}

fn unanimous_name<'a>(votes: &BTreeMap<&'a str, BTreeSet<&str>>, min_references: usize) -> Option<&'a str> {
    let mut names = votes.iter();
    let (&name, labels) = names.next()?;
    let is_unanimous = names.next().is_none() && labels.len() >= min_references;

    is_unanimous.then_some(name)
}

fn direct_matches(schema: &ReportedSchema, reference: &ProtoSchema) -> BTreeMap<usize, usize> {
    let mut found = BTreeMap::new();
    let mut is_claimed = vec![false; schema.messages.len()];

    for (reference_index, message) in reference.messages.iter().enumerate() {
        let by_comment = message
            .client_name
            .as_deref()
            .and_then(|name| schema.message_by_name(name));
        let by_name = || schema.message_by_name(&message.name);
        let Some(index) = by_comment.or_else(by_name) else {
            continue;
        };

        claim(&mut found, &mut is_claimed, reference_index, index);
    }

    found
}

fn readable_names(references: &[Reference], matches: &[BTreeMap<usize, usize>]) -> HashMap<String, usize> {
    let mut names = HashMap::new();

    for (reference, found) in references.iter().zip(matches) {
        for (&reference_index, &message) in found {
            let name = &reference.schema.messages[reference_index].name;

            if !is_obfuscated_name(name) {
                names.entry(name.clone()).or_insert(message);
            }
        }
    }

    names
}

fn add_named_matches(
    reference: &ProtoSchema,
    known_names: &HashMap<String, usize>,
    found: &mut BTreeMap<usize, usize>,
) {
    let mut is_claimed: BTreeSet<usize> = found.values().copied().collect();

    for (reference_index, message) in reference.messages.iter().enumerate() {
        let Some(&index) = known_names.get(&message.name) else {
            continue;
        };

        if !found.contains_key(&reference_index) && is_claimed.insert(index) {
            found.insert(reference_index, index);
        }
    }
}

fn propagate_through_field_types(schema: &ReportedSchema, reference: &ProtoSchema, found: &mut BTreeMap<usize, usize>) {
    let index_by_name = reference.message_index_by_name();
    let mut is_claimed = vec![false; schema.messages.len()];
    let mut pending: VecDeque<(usize, usize)> = found.iter().map(|(&left, &right)| (left, right)).collect();

    for &message in found.values() {
        is_claimed[message] = true;
    }

    while let Some((reference_index, message)) = pending.pop_front() {
        let reference_message = &reference.messages[reference_index];

        for (reference_type, nested) in nested_type_pairs(schema, reference_message, message) {
            let Some(&nested_reference) = index_by_name.get(reference_type) else {
                continue;
            };

            if !found.contains_key(&nested_reference) && claim(found, &mut is_claimed, nested_reference, nested) {
                pending.push_back((nested_reference, nested));
            }
        }
    }
}

fn nested_type_pairs<'a>(
    schema: &ReportedSchema,
    reference_message: &'a ProtoMessage,
    message: usize,
) -> Vec<(&'a str, usize)> {
    reference_message
        .fields
        .iter()
        .filter_map(|reference_field| {
            let field = schema.field(message, reference_field.number)?;
            let nested = schema.field_shape(field).message()?;
            let reference_type = match &reference_field.field_type {
                ProtoType::Single(type_name) | ProtoType::Repeated(type_name) => type_name.as_str(),
                ProtoType::Map(..) => return None,
            };

            Some((reference_type, nested))
        })
        .collect()
}

fn claim(found: &mut BTreeMap<usize, usize>, is_claimed: &mut [bool], reference_index: usize, index: usize) -> bool {
    if is_claimed[index] {
        return false;
    }

    is_claimed[index] = true;
    found.insert(reference_index, index);

    true
}

fn field_names<'a>(
    schema: &ReportedSchema,
    enum_names: &HashSet<&str>,
    reference_message: &'a ProtoMessage,
    message: usize,
) -> Vec<(u32, &'a str)> {
    let mut moved = 0;
    let mut kept = 0;
    let mut names = Vec::new();

    for reference_field in &reference_message.fields {
        let Some(field) = schema.field(message, reference_field.number) else {
            continue;
        };

        if !is_obfuscated_name(&reference_field.name) {
            let shape = schema.field_shape(field);
            let has_same_kind = is_same_kind(enum_names, &reference_field.field_type, shape);

            if has_same_kind {
                names.push((reference_field.number, reference_field.name.as_str()));
            }
            continue;
        }

        if reference_field.name == field.name {
            kept += 1;
        } else {
            moved += 1;
        }
    }

    if moved > kept {
        return Vec::new();
    }

    names
}

fn is_same_kind(enum_names: &HashSet<&str>, reference_type: &ProtoType, shape: FieldShape) -> bool {
    match (reference_type, shape) {
        (ProtoType::Single(reference_value), FieldShape::Single(value))
        | (ProtoType::Repeated(reference_value), FieldShape::Repeated(value)) => {
            is_same_value_kind(enum_names, reference_value, value)
        }
        (ProtoType::Map(..), FieldShape::Map(..)) => true,
        _ => false,
    }
}

fn is_same_value_kind(enum_names: &HashSet<&str>, reference_value: &str, value: FieldValue) -> bool {
    match (scalar_kind(reference_value), value) {
        (Some(reference_kind), FieldValue::Scalar(client_type)) => reference_kind == client_type,
        (Some(_), _) | (None, FieldValue::Scalar(_)) => false,
        (None, FieldValue::Message(_)) => !enum_names.contains(reference_value),
        (None, FieldValue::Named(_)) => enum_names.contains(reference_value),
    }
}

fn scalar_kind(proto_type: &str) -> Option<&'static str> {
    let kind = match proto_type {
        "uint32" | "fixed32" => "uint",
        "int32" | "sint32" | "sfixed32" => "int",
        "uint64" | "fixed64" => "ulong",
        "int64" | "sint64" | "sfixed64" => "long",
        "bool" => "bool",
        "string" => "string",
        "bytes" => "ByteString",
        "float" => "float",
        "double" => "double",
        _ => return None,
    };

    Some(kind)
}
