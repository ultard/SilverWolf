use std::cmp::Reverse;

use rayon::prelude::*;
use serde_json::Value;

use decoder::Decoder;
use metadata::model::TypeId;

use crate::DATA_FILE_EXTENSION;

const RANKED_TYPES_KEPT: usize = 4;
const COMPANION_START: char = '.';
const NAME_PART_SEPARATOR: char = '_';
const DIGIT_RUN: char = '#';
const HEX_IDENTIFIER_SEPARATOR: char = '-';

pub fn family_key(data_path: &str) -> String {
    let (folder, file_name) = data_path.rsplit_once('/').unwrap_or(("", data_path));
    let stem = file_name.strip_suffix(DATA_FILE_EXTENSION).unwrap_or(file_name);
    let (name, companion) = stem.split_at(stem.find(COMPANION_START).unwrap_or(stem.len()));
    let first_part = name.split(NAME_PART_SEPARATOR).next().unwrap_or(name);
    let last_part = name.rsplit(NAME_PART_SEPARATOR).next().unwrap_or(name);

    format!(
        "{}/{}*{}{companion}",
        without_digits(folder),
        without_digits(first_part),
        generalized_name_part(last_part)
    )
}

fn generalized_name_part(part: &str) -> String {
    let is_hex_identifier = part.chars().any(|character| character.is_ascii_digit())
        && part
            .chars()
            .all(|character| character.is_ascii_hexdigit() || character == HEX_IDENTIFIER_SEPARATOR);

    if is_hex_identifier {
        return DIGIT_RUN.to_string();
    }

    without_digits(part)
}

fn without_digits(text: &str) -> String {
    let mut generalized = String::with_capacity(text.len());
    for character in text.chars() {
        if !character.is_ascii_digit() {
            generalized.push(character);
        } else if !generalized.ends_with(DIGIT_RUN) {
            generalized.push(DIGIT_RUN);
        }
    }

    generalized
}

pub fn rank_root_types(decoder: &Decoder, candidates: &[TypeId], samples: &[Vec<u8>]) -> Vec<TypeId> {
    let mut ranked: Vec<(Fit, TypeId)> = candidates
        .par_iter()
        .map(|&type_id| (fit(decoder, type_id, samples), type_id))
        .filter(|(fit, _)| fit.decoded_count.0 > 0)
        .collect();
    ranked.sort_unstable();

    ranked
        .into_iter()
        .take(RANKED_TYPES_KEPT)
        .map(|(_, type_id)| type_id)
        .collect()
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Fit {
    decoded_count: Reverse<usize>,
    garbled_text_count: usize,
    value_size: Reverse<usize>,
}

fn fit(decoder: &Decoder, type_id: TypeId, samples: &[Vec<u8>]) -> Fit {
    let values: Vec<Value> = samples
        .iter()
        .filter_map(|bytes| decoder.read_object(bytes, type_id).ok())
        .collect();

    Fit {
        decoded_count: Reverse(values.len()),
        garbled_text_count: values.iter().map(garbled_text_count).sum(),
        value_size: Reverse(values.iter().map(|value| value.to_string().len()).sum()),
    }
}

fn garbled_text_count(value: &Value) -> usize {
    match value {
        Value::String(text) => usize::from(is_garbled(text)),
        Value::Array(elements) => elements.iter().map(garbled_text_count).sum(),
        Value::Object(fields) => fields.values().map(garbled_text_count).sum(),
        _ => 0,
    }
}

fn is_garbled(text: &str) -> bool {
    text.chars().any(|character| {
        character == char::REPLACEMENT_CHARACTER || (character.is_control() && !character.is_whitespace())
    })
}

#[cfg(test)]
mod tests {
    use super::family_key;

    #[test]
    fn numbered_files_of_a_folder_share_a_family() {
        assert_eq!(
            family_key("BakedConfig/Config/LevelOutput/RuntimeFloor/P20241_F20241001.bytes"),
            family_key("BakedConfig/Config/LevelOutput/RuntimeFloor/P10101_F10101001.bytes")
        );
        assert_eq!(
            family_key("BakedConfig/Config/ConfigCharacter/Avatar/Avatar_Kafka_00_Config.bytes"),
            family_key("BakedConfig/Config/ConfigCharacter/Avatar/Avatar_Sparkle_00_Config.bytes")
        );
    }

    #[test]
    fn different_names_and_companions_split_a_folder() {
        let mission = family_key("BakedConfig/Config/Level/Mission/1000101/Mission_100010108.bytes");
        let mission_info = family_key("BakedConfig/Config/Level/Mission/1000101/MissionInfo_1000101.bytes");
        let layout = family_key("BakedConfig/Config/Level/Mission/1000101/MissionInfo_1000101.layout.bytes");

        assert_ne!(mission, mission_info);
        assert_ne!(mission_info, layout);
        assert!(layout.ends_with(".layout"));
    }

    #[test]
    fn a_guid_counts_as_one_number() {
        assert_eq!(
            family_key("BakedConfig/Config/ConfigBooklet/TarotBook/Section_018e09fc-c9fe-459f-a635-00314e354d9f.bytes"),
            family_key("BakedConfig/Config/ConfigBooklet/TarotBook/Section_039ad944-56be-4cd0-94a1-1ca38e16c798.bytes")
        );
    }
}
