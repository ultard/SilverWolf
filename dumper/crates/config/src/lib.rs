mod client_paths;
mod discovery;
mod family;
mod group_loaders;
mod group_root_type;
mod layout_index;
mod numbered_siblings;
mod path_hints;
mod root_candidates;

use std::collections::{BTreeMap, HashMap};

use anyhow::{Context, Result, anyhow};
use serde_json::Value;

use decoder::Decoder;
use install::Archive;
use metadata::model::TypeId;

use client_paths::ClientPaths;
use discovery::Discovery;
use family::rank_root_types;

pub use path_hints::PathHints;

const MANIFEST_PATH: &str = "BakedConfig/ConfigManifest.json";
const DATA_ROOT: &str = "BakedConfig/";
const CONFIG_FOLDER: &str = "Config/";
const SOURCE_EXTENSION: &str = ".json";
const DATA_FILE_EXTENSION: &str = ".bytes";
const LAYOUT_SUFFIX: &str = ".layout";
const COMPANION_SUFFIXES: [&str; 3] = [LAYOUT_SUFFIX, ".partial", ".partial.layout"];

#[derive(Debug, Clone)]
pub struct ConfigFile {
    pub game_path: String,
    pub group: String,
    root_types: Vec<TypeId>,
}

impl ConfigFile {
    pub fn path_in_data_root(&self) -> &str {
        let relative = self.game_path.strip_prefix(DATA_ROOT).unwrap_or(&self.game_path);

        relative.strip_suffix(DATA_FILE_EXTENSION).unwrap_or(relative)
    }
}

pub struct DecodedConfig {
    pub root_type: String,
    pub value: Value,
}

pub struct Configs<'d, 'a> {
    decoder: &'d Decoder<'a>,
    design_data: &'d Archive,
    candidates: Vec<TypeId>,
    all_types: Vec<TypeId>,
    files: Vec<ConfigFile>,
}

impl<'d, 'a> Configs<'d, 'a> {
    pub fn new(decoder: &'d Decoder<'a>, design_data: &'d Archive, hints: &PathHints) -> Result<Self> {
        let metadata = decoder.metadata();
        let manifest = read_manifest(design_data)?;
        let mut files = manifest_files(decoder, design_data, manifest)?;

        let candidates = root_candidates::root_candidates(decoder)?;
        let all_types: Vec<TypeId> = metadata.type_ids().collect();
        let known_files: Vec<(String, Vec<TypeId>)> = files
            .iter()
            .map(|file| (file.game_path.clone(), file.root_types.clone()))
            .collect();

        let client_paths = ClientPaths::find(decoder.program());
        let mut seeds = client_paths.existing_data_paths(hints, design_data);
        seeds.extend(hints.source_paths.iter().map(|source_path| data_path(source_path)));
        seeds.extend(known_files.iter().map(|(game_path, _)| game_path.clone()));

        let discovered = Discovery::new(
            decoder,
            design_data,
            &client_paths,
            &candidates,
            &all_types,
            metadata.type_named(layout_index::LAYOUT_INDEX_CLASS),
        )
        .run(seeds, &known_files)?;

        for (family, members) in discovered.members_by_family {
            let root_types = &discovered.ranked_by_family[&family];

            files.extend(members.into_iter().map(|game_path| ConfigFile {
                game_path,
                group: family.clone(),
                root_types: root_types.clone(),
            }));
        }

        files.sort_unstable_by(|first, second| first.game_path.cmp(&second.game_path));

        Ok(Self {
            decoder,
            design_data,
            candidates,
            all_types,
            files,
        })
    }

    pub fn files(&self) -> &[ConfigFile] {
        &self.files
    }

    pub fn read(&self, file: &ConfigFile) -> Result<DecodedConfig> {
        let bytes = self
            .design_data
            .read(&file.game_path)?
            .with_context(|| format!("{} is not in the design data", file.game_path))?;

        let mut first_error = None;

        for &root_type in &file.root_types {
            match self.decoder.read_object(&bytes, root_type) {
                Ok(value) => return Ok(self.decoded(root_type, value)),
                Err(error) => {
                    let type_name = self.decoder.metadata().full_name(root_type);
                    first_error.get_or_insert(error.context(format!("as {type_name}")));
                }
            }
        }

        let samples = std::slice::from_ref(&bytes);
        let mut ranked = rank_root_types(self.decoder, &self.candidates, samples);
        if ranked.is_empty() {
            ranked = rank_root_types(self.decoder, &self.all_types, samples);
        }

        let Some((root_type, value)) = decode_first(self.decoder, &bytes, &ranked) else {
            return Err(first_error.unwrap_or_else(|| anyhow!("no config class decodes it")));
        };

        Ok(self.decoded(root_type, value))
    }

    fn decoded(&self, root_type: TypeId, value: Value) -> DecodedConfig {
        DecodedConfig {
            root_type: self.decoder.metadata().full_name(root_type),
            value,
        }
    }
}

fn manifest_files(
    decoder: &Decoder,
    design_data: &Archive,
    manifest: BTreeMap<String, Vec<String>>,
) -> Result<Vec<ConfigFile>> {
    let loaded_types_by_group = group_loaders::group_root_types(decoder)?;
    let mut root_type_by_group = HashMap::new();

    for (group, game_paths) in &manifest {
        let Some(loaded_types) = loaded_types_by_group.get(group) else {
            continue;
        };

        let root_type = group_root_type::choose_root_type(decoder, design_data, loaded_types, game_paths)?;
        if let Some(root_type) = root_type {
            root_type_by_group.insert(group.clone(), root_type);
        }
    }

    let mut files = Vec::new();

    for (group, game_paths) in manifest {
        let root_types: Vec<TypeId> = root_type_by_group.get(&group).copied().into_iter().collect();

        files.extend(game_paths.into_iter().map(|game_path| ConfigFile {
            game_path,
            group: group.clone(),
            root_types: root_types.clone(),
        }));
    }

    Ok(files)
}

fn decode_first(decoder: &Decoder, bytes: &[u8], root_types: &[TypeId]) -> Option<(TypeId, Value)> {
    root_types
        .iter()
        .find_map(|&root_type| Some((root_type, decoder.read_object(bytes, root_type).ok()?)))
}

fn read_manifest(design_data: &Archive) -> Result<BTreeMap<String, Vec<String>>> {
    let bytes = design_data
        .read(MANIFEST_PATH)?
        .with_context(|| format!("{MANIFEST_PATH} is not in the design data"))?;
    let manifest: BTreeMap<String, Vec<String>> =
        serde_json::from_slice(&bytes).with_context(|| format!("{MANIFEST_PATH} is not a map of path lists"))?;

    Ok(manifest
        .into_iter()
        .map(|(group, source_paths)| (group, source_paths.iter().map(|path| data_path(path)).collect()))
        .collect())
}

fn data_path(source_path: &str) -> String {
    let stem = source_path
        .strip_suffix(SOURCE_EXTENSION)
        .or_else(|| source_path.strip_suffix(DATA_FILE_EXTENSION))
        .unwrap_or(source_path);

    format!("{DATA_ROOT}{stem}{DATA_FILE_EXTENSION}")
}

fn source_path_in(text: &str) -> Option<&str> {
    let start = text
        .match_indices(CONFIG_FOLDER)
        .map(|(start, _)| start)
        .find(|&start| start == 0 || text.as_bytes()[start - 1] == b'/')?;

    Some(text[start..].trim())
}

#[cfg(test)]
mod tests {
    use super::{data_path, source_path_in};

    #[test]
    fn a_source_path_maps_to_its_data_path() {
        assert_eq!(
            data_path("Config/ConfigRedDot/RedDotGraphConfig.json"),
            "BakedConfig/Config/ConfigRedDot/RedDotGraphConfig.bytes"
        );
        assert_eq!(data_path("Config/A/B.bytes"), "BakedConfig/Config/A/B.bytes");
    }

    #[test]
    fn a_config_path_is_found_inside_longer_strings() {
        assert_eq!(source_path_in("Config/Level/A.json"), Some("Config/Level/A.json"));
        assert_eq!(
            source_path_in("BakedConfig/Config/Level/A.bytes"),
            Some("Config/Level/A.bytes")
        );
        assert_eq!(source_path_in("ResConfig/AssemNPC/AssemNPCConfig.asset"), None);
        assert_eq!(source_path_in("Effects/Eff_Prefab/A.prefab"), None);
    }
}
