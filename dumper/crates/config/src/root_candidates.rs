use anyhow::{Context, Result};

use decoder::{Decoder, Shape, shape};
use metadata::model::{TypeId, TypeRefKind};

const CONFIG_LOADER_CLASS: &str = "RPG.GameCore.GameCoreConfigLoader";

pub fn root_candidates(decoder: &Decoder) -> Result<Vec<TypeId>> {
    let mut candidates = Vec::new();
    for root_type in loader_return_types(decoder)? {
        candidates.push(root_type);
        candidates.extend(decoder.tagged_ancestors(root_type));
    }
    candidates.sort_unstable();
    candidates.dedup();

    Ok(candidates)
}

pub fn loader_return_types(decoder: &Decoder) -> Result<Vec<TypeId>> {
    let metadata = decoder.metadata();
    let loader = metadata
        .type_named(CONFIG_LOADER_CLASS)
        .with_context(|| format!("the client has no {CONFIG_LOADER_CLASS}"))?;

    let mut root_types: Vec<TypeId> = metadata
        .methods_of(metadata.type_definition(loader))
        .filter(|(_, method)| {
            matches!(method.parameters.as_slice(), [parameter]
                if metadata.type_ref_kind(parameter.type_ref) == Some(TypeRefKind::String))
        })
        .filter_map(|(_, method)| match shape(metadata, method.return_type) {
            Shape::Definition(root_type) => Some(root_type),
            _ => None,
        })
        .collect();
    root_types.sort_unstable();
    root_types.dedup();

    Ok(root_types)
}
