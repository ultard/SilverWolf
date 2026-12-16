use std::collections::HashMap;

use rayon::prelude::*;

use install::Archive;

const MAX_SIBLING_NUMBER: u64 = 5000;
const NUMBERS_PAST_HIGHEST: u64 = 32;

pub fn numbered_siblings<'a>(found: impl Iterator<Item = &'a String>, design_data: &Archive) -> Vec<String> {
    let mut numbers_by_pattern: HashMap<(&str, &str), Vec<&str>> = HashMap::new();
    for path in found {
        if let Some((before, number, after)) = split_last_number(path) {
            numbers_by_pattern.entry((before, after)).or_default().push(number);
        }
    }

    numbers_by_pattern
        .into_par_iter()
        .flat_map_iter(|((before, after), numbers)| {
            sibling_numbers(&numbers)
                .into_iter()
                .map(move |number| format!("{before}{number}{after}"))
                .filter(|path| design_data.contains(path))
        })
        .collect()
}

fn split_last_number(path: &str) -> Option<(&str, &str, &str)> {
    let name_start = path.rfind('/').map_or(0, |slash| slash + 1);
    let number_end = path[name_start..].rfind(|character: char| character.is_ascii_digit())? + name_start + 1;
    let number_start = path[name_start..number_end]
        .rfind(|character: char| !character.is_ascii_digit())
        .map_or(name_start, |before| name_start + before + 1);

    Some((
        &path[..number_start],
        &path[number_start..number_end],
        &path[number_end..],
    ))
}

fn sibling_numbers(numbers: &[&str]) -> Vec<String> {
    let highest = numbers.iter().filter_map(|number| number.parse::<u64>().ok()).max();
    let Some(highest) = highest.filter(|&highest| highest <= MAX_SIBLING_NUMBER) else {
        return Vec::new();
    };
    let is_padded = numbers.iter().any(|number| number.len() > 1 && number.starts_with('0'));
    let width = if is_padded {
        numbers.iter().map(|number| number.len()).min().unwrap_or(0)
    } else {
        0
    };

    (0..=highest + NUMBERS_PAST_HIGHEST)
        .map(|number| format!("{number:0width$}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{sibling_numbers, split_last_number};

    #[test]
    fn the_last_number_of_the_file_name_varies() {
        assert_eq!(
            split_last_number("Config/Level/GroupGraph/F20502001/Group_F20502001_G18.bytes"),
            Some(("Config/Level/GroupGraph/F20502001/Group_F20502001_G", "18", ".bytes"))
        );
        assert_eq!(split_last_number("Config/Level/F1/Bridge.bytes"), None);
    }

    #[test]
    fn padded_numbers_stay_padded() {
        let numbers = sibling_numbers(&["0003", "0036"]);

        assert_eq!(numbers.first().map(String::as_str), Some("0000"));
        assert!(numbers.contains(&"0068".to_owned()));
        assert_eq!(numbers.len(), 36 + 32 + 1);
    }

    #[test]
    fn ids_are_too_large_to_try() {
        assert!(sibling_numbers(&["100010108"]).is_empty());
    }
}
