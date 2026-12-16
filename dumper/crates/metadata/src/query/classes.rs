use std::collections::HashMap;

use crate::model::{Constant, Metadata, TypeId, TypeRefKind};

const STATIC_CONSTRUCTOR: &str = ".cctor";

impl Metadata {
    pub fn type_named(&self, full_name: &str) -> Option<TypeId> {
        let name = full_name.rsplit('.').next()?;

        self.type_ids()
            .filter(|&id| self.type_definition(id).name == name)
            .find(|&id| self.full_name(id) == full_name)
    }

    pub fn base_class(&self, id: TypeId) -> Option<TypeId> {
        let parent = self.type_definition(id).parent?;

        match self.type_ref_kind(parent)? {
            TypeRefKind::Class(base) | TypeRefKind::ValueType(base) => Some(base),
            _ => None,
        }
    }

    pub fn derives_from(&self, class: TypeId, base: TypeId) -> bool {
        let mut current = Some(class);

        while let Some(type_id) = current {
            if type_id == base {
                return true;
            }

            current = self.base_class(type_id);
        }

        false
    }

    pub fn static_constructor(&self, id: TypeId) -> Option<u64> {
        self.method_rva(id, STATIC_CONSTRUCTOR)
    }

    pub fn method_rva(&self, id: TypeId, name: &str) -> Option<u64> {
        self.methods_of(self.type_definition(id))
            .find(|(_, method)| method.name == name)
            .map(|(_, method)| method.rva)
            .filter(|&rva| rva != 0)
    }

    pub fn enum_names(&self, id: TypeId) -> HashMap<i64, String> {
        self.type_definition(id)
            .fields
            .iter()
            .filter(|field| field.attributes.is_literal())
            .filter_map(|field| match field.constant {
                Some(Constant::Integer(value)) => Some((value as i64, field.name.clone())),
                _ => None,
            })
            .collect()
    }
}
