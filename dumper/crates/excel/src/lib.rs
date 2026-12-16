use std::collections::BTreeMap;

use anyhow::{Context, Result};
use rayon::prelude::*;
use serde_json::Value;

use decoder::{Decoder, Program, Shape, shape};
use install::Archive;
use metadata::model::TypeId;

const DATA_ROOT: &str = "BakedConfig/";
const DATA_FILE_EXTENSION: &str = ".bytes";
const TABLE_CLASS_SUFFIX: &str = "ExcelTable";
const MAX_LANGUAGE_CODE_LENGTH: usize = 4;
/// Some tables start with a zero byte before the row count. A table that is only that byte has no rows.
const TABLE_MARKER: u8 = 0;

#[derive(Debug, Clone)]
pub struct ExcelTable {
    pub game_path: String,
    pub row_type: TypeId,
    pub row_type_name: String,
}

impl ExcelTable {
    pub fn name(&self) -> &str {
        let file_name = self.game_path.rsplit('/').next().unwrap_or(&self.game_path);

        file_name.strip_suffix(DATA_FILE_EXTENSION).unwrap_or(file_name)
    }

    pub fn path_in_data_root(&self) -> &str {
        let relative = self.game_path.strip_prefix(DATA_ROOT).unwrap_or(&self.game_path);

        relative.strip_suffix(DATA_FILE_EXTENSION).unwrap_or(relative)
    }
}

pub struct Excel<'d, 'a> {
    decoder: &'d Decoder<'a>,
    design_data: &'d Archive,
    tables: Vec<ExcelTable>,
}

impl<'d, 'a> Excel<'d, 'a> {
    pub fn new(decoder: &'d Decoder<'a>, design_data: &'d Archive) -> Self {
        Self {
            decoder,
            design_data,
            tables: discover_tables(decoder, design_data),
        }
    }

    pub fn tables(&self) -> &[ExcelTable] {
        &self.tables
    }

    pub fn read_table(&self, table: &ExcelTable) -> Result<Vec<Value>> {
        let bytes = self
            .design_data
            .read(&table.game_path)?
            .with_context(|| format!("{} is not in the design data", table.game_path))?;
        let rows = match bytes.split_first() {
            Some((&TABLE_MARKER, rest)) if !rest.is_empty() => rest,
            _ => bytes.as_slice(),
        };

        self.decoder.read_rows(rows, table.row_type)
    }
}

struct TableClass {
    type_id: TypeId,
    row_type: TypeId,
    constructor: u64,
}

fn discover_tables(decoder: &Decoder, design_data: &Archive) -> Vec<ExcelTable> {
    let program = decoder.program();
    let data_folders: Vec<&str> = program
        .usages
        .string_literals()
        .filter(|literal| literal.starts_with(DATA_ROOT) && literal.ends_with('/'))
        .collect();
    let language_codes: Vec<&str> = program
        .usages
        .string_literals()
        .filter(|literal| is_language_code(literal))
        .collect();

    let type_ids: Vec<TypeId> = program.metadata.type_ids().collect();
    let table_classes: Vec<TableClass> = type_ids
        .par_iter()
        .filter_map(|&type_id| table_class(decoder, type_id))
        .collect();

    let mut tables = BTreeMap::new();
    for TableClass {
        type_id,
        row_type,
        constructor,
    } in table_classes
    {
        let mut game_paths: Vec<String> = loaded_literals(program, constructor)
            .iter()
            .flat_map(|literal| candidate_paths(literal, &data_folders))
            .filter(|game_path| design_data.contains(game_path))
            .collect();

        if game_paths.is_empty() {
            let table_name = program
                .metadata
                .type_definition(type_id)
                .name
                .trim_end_matches(TABLE_CLASS_SUFFIX);
            game_paths = localized_paths(table_name, &data_folders, &language_codes)
                .filter(|game_path| design_data.contains(game_path))
                .collect();
        }

        for game_path in game_paths {
            tables.entry(game_path.clone()).or_insert_with(|| ExcelTable {
                game_path,
                row_type,
                row_type_name: program.metadata.full_name(row_type),
            });
        }
    }

    tables.into_values().collect()
}

fn table_class(decoder: &Decoder, type_id: TypeId) -> Option<TableClass> {
    let program = decoder.program();
    let constructor = program.metadata.static_constructor(type_id)?;

    program
        .metadata
        .type_definition(type_id)
        .fields
        .iter()
        .filter(|field| field.attributes.is_static())
        .find_map(|field| {
            let Shape::Generic { arguments, .. } = shape(program.metadata, field.type_ref) else {
                return None;
            };
            let Some(Shape::Definition(row_type)) = arguments.last() else {
                return None;
            };

            decoder.readers().rva(*row_type).map(|_| TableClass {
                type_id,
                row_type: *row_type,
                constructor,
            })
        })
}

fn loaded_literals<'a>(program: &Program<'a>, function: u64) -> Vec<&'a str> {
    program
        .code
        .instructions(function)
        .iter()
        .filter(|instruction| instruction.is_ip_rel_memory_operand())
        .filter_map(|instruction| program.usages.string_literal(instruction.ip_rel_memory_address()))
        .collect()
}

fn candidate_paths(literal: &str, data_folders: &[&str]) -> Vec<String> {
    if literal.ends_with(DATA_FILE_EXTENSION) {
        return vec![literal.to_owned()];
    }

    data_folders
        .iter()
        .map(|folder| format!("{folder}{literal}{DATA_FILE_EXTENSION}"))
        .collect()
}

fn localized_paths<'a>(
    table_name: &'a str,
    data_folders: &'a [&str],
    language_codes: &'a [&str],
) -> impl Iterator<Item = String> + 'a {
    data_folders.iter().flat_map(move |folder| {
        language_codes
            .iter()
            .map(move |code| format!("{folder}{table_name}_{code}{DATA_FILE_EXTENSION}"))
    })
}

fn is_language_code(literal: &str) -> bool {
    (2..=MAX_LANGUAGE_CODE_LENGTH).contains(&literal.len()) && literal.bytes().all(|byte| byte.is_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_table_name_joins_every_data_folder() {
        let folders = ["BakedConfig/ExcelOutput/", "BakedConfig/ExcelOutputGameCore/"];

        assert_eq!(
            candidate_paths("ItemConfig", &folders),
            [
                "BakedConfig/ExcelOutput/ItemConfig.bytes",
                "BakedConfig/ExcelOutputGameCore/ItemConfig.bytes"
            ]
        );
        assert_eq!(candidate_paths("A/B.bytes", &folders), ["A/B.bytes"]);
    }

    #[test]
    fn a_table_is_named_after_its_file() {
        let table = ExcelTable {
            game_path: "BakedConfig/ExcelOutput/ItemConfig.bytes".to_owned(),
            row_type: TypeId(0),
            row_type_name: String::new(),
        };

        assert_eq!(table.name(), "ItemConfig");
    }
}
