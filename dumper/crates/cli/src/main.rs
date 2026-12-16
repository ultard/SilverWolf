mod args;
mod dump;
mod steps;

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::Parser;

use install::GameInstall;

use crate::args::{Args, Step};
use crate::dump::Dump;

fn main() -> Result<()> {
    env_logger::Builder::new()
        .filter_level(log::LevelFilter::Info)
        .format_timestamp(None)
        .format_target(false)
        .parse_default_env()
        .init();

    let args = Args::parse();
    let install = locate_install(args.game.as_deref())?;
    let out = match &args.out {
        Some(out) => out.clone(),
        None => install.dumps_folder().join(install.client_build()?.name()),
    };

    log::info!("dumping {} into {}", install.root.display(), out.display());

    let mut dump = Dump::new(install, args.references.clone());

    for step in args.steps() {
        dump.run(step, &step_folder(&out, step)?)?;
    }

    Ok(())
}

fn locate_install(game: Option<&Path>) -> Result<GameInstall> {
    if let Some(game) = game {
        return GameInstall::locate(game);
    }

    match GameInstall::beside_current_exe() {
        Some(install) => Ok(install),
        None => bail!("game not found"),
    }
}

fn step_folder(out: &Path, step: Step) -> Result<PathBuf> {
    let folder = out.join(step.folder());

    fs::create_dir_all(&folder).with_context(|| format!("cannot create {}", folder.display()))?;

    Ok(folder)
}
