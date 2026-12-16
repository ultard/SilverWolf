mod archive;
mod build;

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use pe::{Image, Layout};

pub use archive::{Archive, ArchiveKind, path_hash};
pub use build::ClientBuild;

const GAME_ASSEMBLY: &str = "GameAssembly.dll";
const METADATA_FOLDER: &str = "StarRail_Data/il2cpp_data/Metadata";
const GLOBAL_METADATA: &str = "global-metadata.dat";
const STARTUP_METADATA: &str = "startup-metadata.dat";
const DUMPS_FOLDER: &str = "dumps";

#[derive(Clone, Debug)]
pub struct GameInstall {
    pub root: PathBuf,
    pub game_assembly: PathBuf,
    pub global_metadata: PathBuf,
    pub startup_metadata: PathBuf,
}

impl GameInstall {
    pub fn locate(root: &Path) -> Result<Self> {
        let metadata_folder = root.join(METADATA_FOLDER);
        let install = Self {
            root: root.to_path_buf(),
            game_assembly: root.join(GAME_ASSEMBLY),
            global_metadata: metadata_folder.join(GLOBAL_METADATA),
            startup_metadata: metadata_folder.join(STARTUP_METADATA),
        };

        for path in [
            &install.game_assembly,
            &install.global_metadata,
            &install.startup_metadata,
        ] {
            if !path.is_file() {
                bail!(
                    "{} is missing, so {} is not a game install",
                    path.display(),
                    root.display()
                );
            }
        }

        Ok(install)
    }

    pub fn beside_current_exe() -> Option<Self> {
        let exe = std::env::current_exe().ok()?;

        Self::locate(exe.parent()?).ok()
    }

    pub fn dumps_folder(&self) -> PathBuf {
        self.root.join(DUMPS_FOLDER)
    }

    pub fn sessions_folder(&self) -> PathBuf {
        self.root.join(session::SESSIONS_FOLDER)
    }

    pub fn client_build(&self) -> Result<ClientBuild> {
        let bytes = self.read_game_assembly()?;
        let image = Image::parse(&bytes, Layout::File)
            .with_context(|| format!("cannot read {}", self.game_assembly.display()))?;

        Ok(ClientBuild::of(&image))
    }

    pub fn open_archive(&self, kind: ArchiveKind) -> Result<Archive> {
        Archive::open(&self.root, kind)
    }

    pub fn read_game_assembly(&self) -> Result<Vec<u8>> {
        read(&self.game_assembly)
    }

    pub fn read_global_metadata(&self) -> Result<Vec<u8>> {
        read(&self.global_metadata)
    }

    pub fn read_startup_metadata(&self) -> Result<Vec<u8>> {
        read(&self.startup_metadata)
    }
}

fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).with_context(|| format!("cannot read {}", path.display()))
}
