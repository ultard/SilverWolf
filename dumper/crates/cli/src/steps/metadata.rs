use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result};

use install::GameInstall;
use metadata::{Metadata, write};

pub fn load(install: &GameInstall) -> Result<Metadata> {
    let started = Instant::now();
    let metadata = Metadata::load(
        install.read_game_assembly()?,
        &install.read_global_metadata()?,
        &install.read_startup_metadata()?,
    )
    .context("cannot decrypt the metadata")?;

    log::info!(
        "decrypted {} images, {} types and {} methods in {:.1}s",
        metadata.images().len(),
        metadata.types().len(),
        metadata.methods().len(),
        started.elapsed().as_secs_f32()
    );

    for warning in metadata.warnings() {
        log::warn!("{warning}");
    }

    Ok(metadata)
}

pub fn write(metadata: &Metadata, folder: &Path) -> Result<()> {
    write_file(folder, "dump.cs", |output| write::dump_cs::write(metadata, output))?;
    write_file(folder, "il2cpp.h", |output| {
        write::il2cpp_header::write(metadata, output)
    })?;

    write_file(folder, "script.json", |output| write::script::write(metadata, output))?;
    write_file(folder, "string-literals.json", |output| {
        write::string_literals::write(metadata, output)
    })
}

fn write_file(folder: &Path, name: &str, write: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> Result<()> {
    let path = folder.join(name);
    let file = File::create(&path).with_context(|| format!("cannot create {}", path.display()))?;
    let mut output = BufWriter::new(file);

    write(&mut output)
        .and_then(|()| output.flush())
        .with_context(|| format!("cannot write {}", path.display()))?;

    log::info!("wrote {}", path.display());

    Ok(())
}
