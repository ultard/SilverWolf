use std::collections::HashSet;

use anyhow::Result;
use rayon::prelude::*;
use serde_json::Value;

use decoder::Decoder;
use install::Archive;
use metadata::model::TypeId;

use crate::root_candidates::loader_return_types;

pub const LAYOUT_INDEX_CLASS: &str = "RPG.GameCore.ConfigBakeLayoutInfoList";
const DATA_FILE_EXTENSION: &str = ".bytes";
const LAYOUT_FILE_EXTENSION: &str = ".layout.bytes";
const LAYOUT_ENTRIES_FIELD: &str = "BakeInfoLayouts";
const ENTRY_NAME_FIELD: &str = "UniqueName";

pub fn holding_root_types(
    decoder: &Decoder,
    design_data: &Archive,
    layout_index: TypeId,
    game_paths: &[String],
) -> Result<Vec<TypeId>> {
    let Some(sample) = first_indexed_file(decoder, design_data, layout_index, game_paths)? else {
        return Ok(Vec::new());
    };

    Ok(loader_return_types(decoder)?
        .into_par_iter()
        .filter(|&type_id| sample.is_held_by(decoder, type_id))
        .collect())
}

struct IndexedFile {
    bytes: Vec<u8>,
    entry_names: HashSet<String>,
}

impl IndexedFile {
    fn is_held_by(&self, decoder: &Decoder, type_id: TypeId) -> bool {
        let Ok(root) = decoder.read_object(&self.bytes, type_id) else {
            return false;
        };
        let held_names = held_entry_names(&root);

        self.entry_names.iter().all(|name| held_names.contains(name.as_str()))
    }
}

fn first_indexed_file(
    decoder: &Decoder,
    design_data: &Archive,
    layout_index: TypeId,
    game_paths: &[String],
) -> Result<Option<IndexedFile>> {
    for game_path in game_paths {
        let Some(stem) = game_path.strip_suffix(DATA_FILE_EXTENSION) else {
            continue;
        };
        let Some(layout) = design_data.read(&format!("{stem}{LAYOUT_FILE_EXTENSION}"))? else {
            continue;
        };
        let entry_names = layout_entry_names(&decoder.read_object(&layout, layout_index)?);
        if entry_names.is_empty() {
            continue;
        }

        let Some(bytes) = design_data.read(game_path)? else {
            continue;
        };

        return Ok(Some(IndexedFile { bytes, entry_names }));
    }

    Ok(None)
}

fn layout_entry_names(layout: &Value) -> HashSet<String> {
    layout[LAYOUT_ENTRIES_FIELD]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry[ENTRY_NAME_FIELD].as_str())
        .map(str::to_owned)
        .collect()
}

fn held_entry_names(root: &Value) -> HashSet<&str> {
    let Value::Object(fields) = root else {
        return HashSet::new();
    };

    fields.values().flat_map(collection_entry_names).collect()
}

fn collection_entry_names(collection: &Value) -> Vec<&str> {
    match collection {
        Value::Object(entries) => entries.keys().map(String::as_str).collect(),
        Value::Array(elements) => elements
            .iter()
            .filter_map(Value::as_object)
            .flat_map(|element| element.values().filter_map(Value::as_str))
            .collect(),
        _ => Vec::new(),
    }
}
