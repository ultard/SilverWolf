use std::cmp::Reverse;

use anyhow::Result;
use rayon::prelude::*;

use decoder::Decoder;
use install::Archive;
use metadata::model::TypeId;

use crate::layout_index;

pub fn choose_root_type(
    decoder: &Decoder,
    design_data: &Archive,
    loaded_types: &[TypeId],
    game_paths: &[String],
) -> Result<Option<TypeId>> {
    let layout_index = decoder.metadata().type_named(layout_index::LAYOUT_INDEX_CLASS);

    let mut candidates = Vec::new();
    for &loaded_type in loaded_types {
        if Some(loaded_type) != layout_index {
            candidates.push(loaded_type);
            continue;
        }

        candidates.extend(layout_index::holding_root_types(
            decoder,
            design_data,
            loaded_type,
            game_paths,
        )?);
    }
    candidates.sort_unstable();
    candidates.dedup();

    if candidates.len() <= 1 {
        return Ok(candidates.first().copied());
    }

    let group_files = game_paths
        .iter()
        .filter_map(|game_path| design_data.read(game_path).transpose())
        .collect::<Result<Vec<_>>>()?;
    let mut ranked: Vec<(Reverse<usize>, usize, TypeId)> = candidates
        .iter()
        .map(|&type_id| {
            let decoded_count = group_files
                .par_iter()
                .filter(|bytes| decoder.read_object(bytes, type_id).is_ok())
                .count();
            let field_count = decoder.metadata().type_definition(type_id).fields.len();

            (Reverse(decoded_count), field_count, type_id)
        })
        .collect();
    ranked.sort_unstable();

    Ok(match ranked.as_slice() {
        [(decoded, fields, root_type), next, ..] if (&next.0, &next.1) != (decoded, fields) => Some(*root_type),
        [(_, _, root_type)] => Some(*root_type),
        _ => None,
    })
}
