use std::collections::HashSet;

use crate::model::{Metadata, TypeId, TypeRefId, TypeRefKind};

impl Metadata {
    pub fn resolve_type_ref(&self, id: TypeRefId) -> Option<TypeId> {
        let type_ref = self.type_ref(id)?;

        match type_ref.kind {
            TypeRefKind::GenericInstance(class) => self.generic_class(class).map(|class| class.definition),
            _ => type_ref.definition(),
        }
    }

    pub fn is_assignable_from(&self, target: TypeId, source: TypeId) -> bool {
        let mut seen = HashSet::new();
        let mut pending = vec![source];

        while let Some(current) = pending.pop() {
            if current == target {
                return true;
            }

            if !seen.insert(current) {
                continue;
            }

            let definition = self.type_definition(current);
            let parent = definition.parent.and_then(|parent| self.resolve_type_ref(parent));

            pending.extend(parent);
            pending.extend(definition.interfaces.iter().filter_map(|&id| self.resolve_type_ref(id)));
        }

        false
    }
}
