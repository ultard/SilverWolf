use std::collections::HashMap;

use crate::model::{Metadata, TypeId, UsageTarget};

pub struct UsageIndex<'a> {
    literal_by_slot: HashMap<u64, &'a str>,
    class_by_slot: HashMap<u64, TypeId>,
    method_by_slot: HashMap<u64, u64>,
}

impl<'a> UsageIndex<'a> {
    pub fn new(metadata: &'a Metadata) -> Self {
        let mut index = Self {
            literal_by_slot: HashMap::new(),
            class_by_slot: HashMap::new(),
            method_by_slot: HashMap::new(),
        };

        for usage in metadata.usages() {
            index.add(metadata, usage.slot, &usage.target);
        }

        index
    }

    fn add(&mut self, metadata: &'a Metadata, slot: u64, target: &'a UsageTarget) {
        match target {
            UsageTarget::StringLiteral(value) => _ = self.literal_by_slot.insert(slot, value),
            UsageTarget::TypeInfo(type_ref) => {
                let Some(type_id) = metadata.type_ref(*type_ref).and_then(|type_ref| type_ref.definition()) else {
                    return;
                };

                self.class_by_slot.insert(slot, type_id);
            }
            UsageTarget::Method(method) => {
                let rva = metadata.method(*method).rva;

                if rva != 0 {
                    self.method_by_slot.insert(slot, rva);
                }
            }
            UsageTarget::MethodSpec { .. } => {}
        }
    }

    pub fn string_literal(&self, slot: u64) -> Option<&'a str> {
        self.literal_by_slot.get(&slot).copied()
    }

    pub fn string_literals(&self) -> impl Iterator<Item = &'a str> + '_ {
        self.literal_by_slot.values().copied()
    }

    pub fn class(&self, slot: u64) -> Option<TypeId> {
        self.class_by_slot.get(&slot).copied()
    }

    pub fn method(&self, slot: u64) -> Option<u64> {
        self.method_by_slot.get(&slot).copied()
    }
}
