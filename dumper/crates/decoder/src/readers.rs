use std::collections::HashMap;

use anyhow::{Context, Result, bail};
use metadata::{
    Metadata,
    model::{Method, TypeId, TypeRefKind},
};
use rayon::prelude::*;

const NAMED_READER: &str = "FromBinary";

pub struct RowReaders {
    reader_type: TypeId,
    varint_reader: u64,
    reader_by_type: HashMap<TypeId, u64>,
}

impl RowReaders {
    pub fn find(metadata: &Metadata) -> Result<Self> {
        let reader_type = metadata
            .methods()
            .iter()
            .filter(|method| method.name == NAMED_READER && method.parameters.len() == 2)
            .find_map(|method| definition_of(metadata, method, 0))
            .context("no data class has a FromBinary method")?;

        let varint_readers: Vec<u64> = metadata
            .methods()
            .par_iter()
            .filter(|method| {
                method.attributes.is_static()
                    && method.rva != 0
                    && metadata.type_ref_kind(method.return_type) == Some(TypeRefKind::UInt64)
                    && method.parameters.len() == 1
                    && definition_of(metadata, method, 0) == Some(reader_type)
            })
            .map(|method| method.rva)
            .collect();
        let varint_reader = match varint_readers.as_slice() {
            [rva] => *rva,
            found => bail!("{} methods look like the varint reader", found.len()),
        };

        let reader_by_type = metadata
            .type_ids()
            .par_bridge()
            .filter_map(|type_id| Some((type_id, reader_of(metadata, reader_type, type_id)?)))
            .collect();

        Ok(Self {
            reader_type,
            varint_reader,
            reader_by_type,
        })
    }

    pub fn varint_reader(&self) -> u64 {
        self.varint_reader
    }

    pub fn rva(&self, type_id: TypeId) -> Option<u64> {
        self.reader_by_type.get(&type_id).copied()
    }

    pub fn type_by_reader(&self) -> HashMap<u64, TypeId> {
        self.reader_by_type
            .iter()
            .map(|(&type_id, &reader)| (reader, type_id))
            .collect()
    }

    pub fn reads_by_ref(&self, metadata: &Metadata, method: &Method) -> bool {
        method.parameters.len() == 2
            && definition_of(metadata, method, 0) == Some(self.reader_type)
            && metadata
                .type_ref(method.parameters[1].type_ref)
                .is_some_and(|type_ref| type_ref.is_by_ref)
    }
}

fn reader_of(metadata: &Metadata, reader_type: TypeId, type_id: TypeId) -> Option<u64> {
    let definition = metadata.type_definition(type_id);

    metadata
        .methods_of(definition)
        .map(|(_, method)| method)
        .find(|method| {
            let target = method
                .parameters
                .get(1)
                .and_then(|parameter| metadata.type_ref(parameter.type_ref));

            method.attributes.is_static()
                && method.parameters.len() == 2
                && definition_of(metadata, method, 0) == Some(reader_type)
                && target.is_some_and(|target| target.is_by_ref && target.definition() == Some(type_id))
        })
        .map(|method| method.rva)
        .filter(|&rva| rva != 0)
}

fn definition_of(metadata: &Metadata, method: &Method, position: usize) -> Option<TypeId> {
    let type_ref = metadata.type_ref(method.parameters.get(position)?.type_ref)?;

    (!type_ref.is_by_ref).then(|| type_ref.definition()).flatten()
}
