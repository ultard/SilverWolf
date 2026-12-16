use std::collections::HashSet;

use serde_json::Value;

use crate::source_path_in;

#[derive(Debug, Clone, Default)]
pub struct PathHints {
    pub(super) source_paths: HashSet<String>,
    pub(super) ids: HashSet<u64>,
    pub(super) id_pairs: HashSet<(u64, u64)>,
}

impl PathHints {
    pub fn add_rows(&mut self, rows: &[Value]) {
        for row in rows {
            add_source_paths(row, &mut self.source_paths);

            let ids = row_ids(row);
            for &first in &ids {
                self.id_pairs.extend(ids.iter().map(|&second| (first, second)));
            }

            self.ids.extend(ids);
        }
    }

    pub fn add_text(&mut self, text: &str) {
        self.source_paths.extend(source_path_in(text).map(str::to_owned));
    }

    pub fn merge(&mut self, other: PathHints) {
        self.source_paths.extend(other.source_paths);
        self.ids.extend(other.ids);
        self.id_pairs.extend(other.id_pairs);
    }

    pub fn merged(mut self, other: PathHints) -> PathHints {
        self.merge(other);

        self
    }

    pub(super) fn add_path_numbers(&mut self, path: &str) {
        let numbers: Vec<u64> = path
            .split(|character: char| !character.is_ascii_digit())
            .filter_map(|run| run.parse().ok())
            .collect();

        for &first in &numbers {
            self.id_pairs.extend(numbers.iter().map(|&second| (first, second)));
        }

        self.ids.extend(numbers);
    }
}

pub(super) fn add_source_paths(value: &Value, source_paths: &mut HashSet<String>) {
    match value {
        Value::String(text) => source_paths.extend(source_path_in(text).map(str::to_owned)),
        Value::Array(elements) => elements
            .iter()
            .for_each(|element| add_source_paths(element, source_paths)),
        Value::Object(fields) => {
            for (key, field) in fields {
                source_paths.extend(source_path_in(key).map(str::to_owned));
                add_source_paths(field, source_paths);
            }
        }
        _ => {}
    }
}

fn row_ids(row: &Value) -> Vec<u64> {
    let Value::Object(fields) = row else {
        return Vec::new();
    };

    let mut ids: Vec<u64> = fields.values().filter_map(Value::as_u64).filter(|&id| id > 0).collect();
    ids.sort_unstable();
    ids.dedup();

    ids
}
