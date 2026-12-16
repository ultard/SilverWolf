use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use anyhow::{Context, Result};
use rayon::prelude::*;

use config::{ConfigFile, Configs, PathHints};
use decoder::Decoder;
use install::{ArchiveKind, GameInstall};
use metadata::Metadata;

use super::json::write_json;

pub fn write(install: &GameInstall, metadata: &Metadata, hints: &PathHints, folder: &Path) -> Result<()> {
    let started = Instant::now();
    let design_data = install.open_archive(ArchiveKind::DesignData)?;

    let decoder = Decoder::new(metadata).context("cannot prepare the binary decoder")?;
    let configs = Configs::new(&decoder, &design_data, hints).context("cannot find the config files")?;
    let files = configs.files();

    log::info!(
        "found {} config files in {:.1}s",
        files.len(),
        started.elapsed().as_secs_f32()
    );

    let written_count = AtomicUsize::new(0);

    files.par_iter().for_each(|file| {
        if write_config(&configs, file, folder) {
            written_count.fetch_add(1, Ordering::Relaxed);
        }
    });

    log::info!(
        "wrote {} of {} config files into {} in {:.1}s",
        written_count.into_inner(),
        files.len(),
        folder.display(),
        started.elapsed().as_secs_f32()
    );

    Ok(())
}

fn write_config(configs: &Configs, file: &ConfigFile, folder: &Path) -> bool {
    let path = folder.join(format!("{}.json", file.path_in_data_root()));
    let written = configs.read(file).and_then(|decoded| write_json(&path, &decoded.value));

    match written {
        Ok(()) => true,
        Err(error) => {
            log::warn!("{}: {error:#}", file.game_path);

            false
        }
    }
}
