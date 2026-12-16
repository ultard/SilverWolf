use std::collections::HashMap;

use rayon::prelude::*;

use metadata::Metadata;
use metadata::model::TypeId;

use crate::naming::readable_name;

use super::functions::{parent_class, reference_class};

/// il2cpp lays out every field after the object header, and a struct's `this` points past where that header would be.
const OBJECT_HEADER_SIZE: u32 = 0x10;

pub struct MemberNames {
    types: Vec<TypeMembers>,
}

struct TypeMembers {
    full_name: String,
    is_value_type: bool,
    parent: Option<usize>,
    fields: HashMap<u32, FieldMember>,
}

struct FieldMember {
    name: Option<String>,
    class: Option<usize>,
}

impl MemberNames {
    pub fn load(metadata: &Metadata) -> Self {
        let types: Vec<TypeMembers> = metadata
            .type_ids()
            .collect::<Vec<TypeId>>()
            .into_par_iter()
            .map(|class| type_members(metadata, class))
            .collect();

        Self { types }
    }

    pub fn type_name(&self, type_index: usize) -> &str {
        &self.types[type_index].full_name
    }

    pub fn field(&self, type_index: usize, displacement: u32) -> Option<&str> {
        self.member(type_index, displacement)?.name.as_deref()
    }

    pub fn field_class(&self, type_index: usize, displacement: u32) -> Option<usize> {
        self.member(type_index, displacement)?.class
    }

    fn member(&self, type_index: usize, displacement: u32) -> Option<&FieldMember> {
        let header = if self.types.get(type_index)?.is_value_type {
            OBJECT_HEADER_SIZE
        } else {
            0
        };
        let offset = displacement.checked_add(header)?;
        let mut current = Some(type_index);

        while let Some(type_index) = current {
            let members = &self.types[type_index];

            if let Some(member) = members.fields.get(&offset) {
                return Some(member);
            }

            current = members.parent;
        }

        None
    }
}

fn type_members(metadata: &Metadata, class: TypeId) -> TypeMembers {
    let definition = metadata.type_definition(class);
    let fields = definition
        .fields
        .iter()
        .filter(|field| field.is_instance() && field.offset != 0)
        .map(|field| {
            let member = FieldMember {
                name: readable_name(&field.name).map(str::to_owned),
                class: reference_class(metadata, field.type_ref),
            };

            (field.offset, member)
        })
        .filter(|(_, member)| member.name.is_some() || member.class.is_some())
        .collect();

    TypeMembers {
        full_name: metadata.full_name(class),
        is_value_type: definition.is_value_type,
        parent: parent_class(metadata, class),
        fields,
    }
}
