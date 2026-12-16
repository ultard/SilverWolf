use crate::is_obfuscated_name;

use crate::client_type;

pub const ROW_CLASS_SUFFIX: &str = "Row";
pub const REPEATED_SUFFIX: &str = "_list";
const SUBJECT_SUFFIXES: [&str; 3] = ["Config", "Data", "Excel"];

/// A name with case and underscores ignored. Protobuf rejects two fields of a message whose names differ only so, as
/// `rank` and `Rank`, and the client's `Retcode` is the schema's `retcode`.
pub fn name_key(name: &str) -> String {
    name.replace('_', "").to_ascii_lowercase()
}

pub fn snake_case(name: &str) -> String {
    let characters: Vec<char> = name.chars().collect();
    let mut snake = String::with_capacity(name.len() + 4);

    for (position, &character) in characters.iter().enumerate() {
        let previous = position.checked_sub(1).map(|previous| characters[previous]);
        let following = &characters[position + 1..];
        let starts_word =
            character.is_ascii_uppercase() && previous.is_some_and(|previous| ends_word(previous, following));

        if starts_word && !snake.ends_with('_') {
            snake.push('_');
        }

        snake.push(character.to_ascii_lowercase());
    }

    snake
}

fn ends_word(previous: char, following: &[char]) -> bool {
    let is_acronym_plural =
        following.first() == Some(&'s') && following.get(1).is_none_or(|next| !next.is_ascii_lowercase());
    let is_acronym_end =
        previous.is_ascii_uppercase() && following.first().is_some_and(char::is_ascii_lowercase) && !is_acronym_plural;

    previous.is_ascii_lowercase() || previous.is_ascii_digit() || is_acronym_end
}

pub fn pascal_case(name: &str) -> String {
    name.split('_')
        .filter(|word| !word.is_empty())
        .map(capitalized)
        .collect()
}

fn capitalized(word: &str) -> String {
    let mut characters = word.chars();
    let first = characters.next().map(|first| first.to_ascii_uppercase());

    first.into_iter().chain(characters).collect()
}

pub fn primary_key_name(row_class: &str) -> String {
    format!("{}_id", row_subject(row_class))
}

pub fn short_primary_key_name(row_class: &str) -> String {
    let subject = row_subject(row_class);
    let last_word = subject.rsplit('_').next().unwrap_or(&subject);

    format!("{last_word}_id")
}

fn row_subject(row_class: &str) -> String {
    let short_name = client_type::short_name(row_class);
    let subject = short_name.strip_suffix(ROW_CLASS_SUFFIX).unwrap_or(short_name);
    let subject = SUBJECT_SUFFIXES
        .iter()
        .find_map(|suffix| subject.strip_suffix(suffix).filter(|stripped| !stripped.is_empty()))
        .unwrap_or(subject);

    snake_case(subject)
}

pub fn readable_name(name: &str) -> Option<&str> {
    let name = name
        .strip_prefix('<')
        .and_then(|rest| rest.split_once(">k__BackingField"))
        .map_or(name, |(property, _)| property);
    let name = name.strip_prefix("m_").unwrap_or(name).trim_start_matches('_');

    let is_identifier = name.starts_with(|first: char| first.is_ascii_alphabetic())
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_');

    (is_identifier && !is_obfuscated_name(name)).then_some(name)
}

pub fn is_row_class(type_name: &str) -> bool {
    let short_name = client_type::short_name(type_name);

    short_name.ends_with(ROW_CLASS_SUFFIX) && readable_name(short_name).is_some()
}

#[cfg(test)]
mod tests {
    use super::{pascal_case, primary_key_name, readable_name, short_primary_key_name, snake_case};

    #[test]
    fn names_change_case_at_word_boundaries() {
        assert_eq!(snake_case("MainMissionID"), "main_mission_id");
        assert_eq!(snake_case("HTTPPort"), "http_port");
        assert_eq!(snake_case("Level2Reward"), "level2_reward");
        assert_eq!(snake_case("AvatarIDs"), "avatar_ids");
        assert_eq!(snake_case("AvatarIDsByType"), "avatar_ids_by_type");
        assert_eq!(snake_case("HTTPServer"), "http_server");
        assert_eq!(pascal_case("lineup_info"), "LineupInfo");
    }

    #[test]
    fn a_row_class_names_its_primary_key() {
        assert_eq!(primary_key_name("RPG.GameCore.ItemRow"), "item_id");
        assert_eq!(primary_key_name("RPG.GameCore.AvatarConfigRow"), "avatar_id");
        assert_eq!(primary_key_name("RPG.GameCore.ConfigRow"), "config_id");
        assert_eq!(primary_key_name("RPG.GameCore.SpecialAvatarRow"), "special_avatar_id");
        assert_eq!(short_primary_key_name("RPG.GameCore.SpecialAvatarRow"), "avatar_id");
        assert_eq!(
            short_primary_key_name("RPG.GameCore.ChallengeGroupConfigRow"),
            "group_id"
        );
        assert_eq!(short_primary_key_name("RPG.GameCore.ItemRow"), "item_id");
    }

    #[test]
    fn member_names_lose_compiler_decoration() {
        assert_eq!(readable_name("<SeasonID>k__BackingField"), Some("SeasonID"));
        assert_eq!(readable_name("m_level"), Some("level"));
        assert_eq!(readable_name("_level"), Some("level"));
        assert_eq!(readable_name("<>c__DisplayClass"), None);
    }
}
