use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use anyhow::{Context, Result};
use rayon::prelude::*;

use config::PathHints;
use install::{ArchiveKind, GameInstall};
use lua::{Chunk, LuaScripts};

pub fn write(install: &GameInstall, folder: &Path) -> Result<PathHints> {
    let started = Instant::now();
    let scripts = LuaScripts::new(install.open_archive(ArchiveKind::Lua)?)?;
    let written_count = AtomicUsize::new(0);
    let partial_count = AtomicUsize::new(0);

    let hints = scripts
        .paths()
        .par_iter()
        .map(|path| {
            let chunk = match write_script(&scripts, path, folder) {
                Ok((chunk, is_partial)) => {
                    written_count.fetch_add(1, Ordering::Relaxed);
                    partial_count.fetch_add(usize::from(is_partial), Ordering::Relaxed);

                    chunk
                }
                Err(error) => {
                    log::warn!("{path}: {error:#}");
                    return PathHints::default();
                }
            };

            hints_of(&chunk)
        })
        .reduce(PathHints::default, PathHints::merged);

    log::info!(
        "decompiled {} of {} scripts into {} in {:.1}s, {} of them partly",
        written_count.into_inner(),
        scripts.paths().len(),
        folder.display(),
        started.elapsed().as_secs_f32(),
        partial_count.into_inner()
    );

    Ok(hints)
}

pub fn hints(install: &GameInstall) -> Result<PathHints> {
    let scripts = LuaScripts::new(install.open_archive(ArchiveKind::Lua)?)?;

    Ok(scripts
        .paths()
        .par_iter()
        .filter_map(|path| scripts.read(path).ok())
        .map(|chunk| hints_of(&chunk))
        .reduce(PathHints::default, PathHints::merged))
}

fn write_script(scripts: &LuaScripts, path: &str, folder: &Path) -> Result<(Chunk, bool)> {
    let chunk = scripts.read(path)?;
    let decompiled = lua::decompile(&chunk);
    let file = folder.join(format!("{path}.lua"));

    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent).with_context(|| format!("cannot create {}", parent.display()))?;
    }

    fs::write(&file, decompiled.source).with_context(|| format!("cannot write {}", file.display()))?;

    Ok((chunk, decompiled.is_partial))
}

fn hints_of(chunk: &Chunk) -> PathHints {
    let mut hints = PathHints::default();

    for string in &chunk.strings {
        hints.add_text(&String::from_utf8_lossy(string));
    }

    hints
}
