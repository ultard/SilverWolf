use std::collections::{HashMap, HashSet};

use super::ident::{fix_name, unique_name};
use crate::{
    model::{GenericClassId, Metadata, TypeId},
    query::strip_generic_arity,
};

pub struct Registry {
    by_type: Vec<String>,
    by_full_name: HashMap<String, String>,
    by_generic_class: HashMap<GenericClassId, String>,
}

impl Registry {
    pub fn new(metadata: &Metadata) -> Self {
        let mut used = HashSet::with_capacity(metadata.types().len());
        let mut by_type = Vec::with_capacity(metadata.types().len());
        let mut by_full_name = HashMap::with_capacity(metadata.types().len());

        for type_id in metadata.type_ids() {
            let full_name = metadata.full_name(type_id);
            let unique = unique_name(fix_name(&full_name), &mut used);

            by_type.push(unique.clone());
            by_full_name.insert(full_name, unique);
        }

        let mut by_generic_class = HashMap::new();

        for class_id in metadata.generic_class_ids() {
            if let Some(full_name) = generic_class_name(metadata, class_id) {
                by_generic_class.insert(class_id, unique_name(fix_name(&full_name), &mut used));
            }
        }

        Self {
            by_type,
            by_full_name,
            by_generic_class,
        }
    }

    pub fn type_name(&self, id: TypeId) -> Option<&str> {
        self.by_type.get(id.index()).map(String::as_str)
    }

    pub fn generic_class_name(&self, id: GenericClassId) -> Option<&str> {
        self.by_generic_class.get(&id).map(String::as_str)
    }

    pub fn by_full_name(&self, full_name: &str) -> Option<&str> {
        self.by_full_name.get(full_name).map(String::as_str)
    }
}

fn generic_class_name(metadata: &Metadata, id: GenericClassId) -> Option<String> {
    let class = metadata.generic_class(id)?;
    let arguments = metadata.generic_instance(class.instance?)?;

    metadata.get_type_definition(class.definition)?;

    let arguments: Vec<&str> = arguments
        .iter()
        .map(|&argument| metadata.reflection_name(argument))
        .collect();

    Some(format!(
        "{}<{}>",
        strip_generic_arity(&metadata.full_name(class.definition)),
        arguments.join(",")
    ))
}
