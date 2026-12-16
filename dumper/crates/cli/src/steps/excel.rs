use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use anyhow::{Context, Result};
use rayon::prelude::*;
use serde_json::Value;

use config::PathHints;
use decoder::Decoder;
use excel::{Excel, ExcelTable};
use install::{ArchiveKind, GameInstall};
use metadata::Metadata;
use recovery::IdColumns;

use super::json::write_json;

#[derive(Default)]
pub struct TableFindings {
    pub path_hints: PathHints,
    pub id_columns: IdColumns,
}

impl TableFindings {
    fn of(table: &ExcelTable, rows: &[Value]) -> Self {
        let mut findings = Self::default();

        findings.path_hints.add_rows(rows);
        findings.id_columns.add_table(table.name(), &table.row_type_name, rows);

        findings
    }

    fn merged(self, other: Self) -> Self {
        Self {
            path_hints: self.path_hints.merged(other.path_hints),
            id_columns: self.id_columns.merged(other.id_columns),
        }
    }
}

pub fn write(install: &GameInstall, metadata: &Metadata, folder: &Path) -> Result<TableFindings> {
    let started = Instant::now();
    let design_data = install.open_archive(ArchiveKind::DesignData)?;
    let decoder = Decoder::new(metadata).context("cannot prepare the binary decoder")?;
    let excel = Excel::new(&decoder, &design_data);
    let tables = excel.tables();
    let written_count = AtomicUsize::new(0);

    let findings = tables
        .par_iter()
        .map(|table| {
            let Some(findings) = write_table(&excel, table, folder) else {
                return TableFindings::default();
            };

            written_count.fetch_add(1, Ordering::Relaxed);

            findings
        })
        .reduce(TableFindings::default, TableFindings::merged);

    log::info!(
        "wrote {} of {} tables into {} in {:.1}s",
        written_count.into_inner(),
        tables.len(),
        folder.display(),
        started.elapsed().as_secs_f32()
    );

    Ok(findings)
}

pub fn findings(install: &GameInstall, metadata: &Metadata) -> Result<TableFindings> {
    let design_data = install.open_archive(ArchiveKind::DesignData)?;
    let decoder = Decoder::new(metadata).context("cannot prepare the binary decoder")?;
    let excel = Excel::new(&decoder, &design_data);

    Ok(excel
        .tables()
        .par_iter()
        .filter_map(|table| Some(TableFindings::of(table, &excel.read_table(table).ok()?)))
        .reduce(TableFindings::default, TableFindings::merged))
}

fn write_table(excel: &Excel, table: &ExcelTable, folder: &Path) -> Option<TableFindings> {
    let path = folder.join(format!("{}.json", table.path_in_data_root()));
    let rows = excel
        .read_table(table)
        .and_then(|rows| write_json(&path, &rows).map(|()| rows));

    match rows {
        Ok(rows) => Some(TableFindings::of(table, &rows)),
        Err(error) => {
            log::warn!("{}: {error:#}", table.game_path);
            None
        }
    }
}
