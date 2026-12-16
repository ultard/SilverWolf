use std::collections::HashMap;

use crate::model::{Metadata, MethodId};

pub struct GenericInstantiations {
    by_method: HashMap<MethodId, Vec<(u64, String)>>,
}

impl GenericInstantiations {
    pub fn new(metadata: &Metadata) -> Self {
        let mut by_method: HashMap<MethodId, Vec<(u64, String)>> = HashMap::new();

        for generic_method in metadata.generic_methods() {
            let spec = &generic_method.spec;
            let name = format!("{}.{}", metadata.spec_type_name(spec), metadata.spec_method_name(spec));

            by_method
                .entry(spec.method)
                .or_default()
                .push((generic_method.rva, name));
        }

        for list in by_method.values_mut() {
            list.sort();
            list.dedup();
        }

        Self { by_method }
    }

    pub fn of(&self, method: MethodId) -> &[(u64, String)] {
        self.by_method.get(&method).map_or(&[], Vec::as_slice)
    }
}
