mod index;

use std::{
    collections::HashMap,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use xxhash_rust::xxh64::xxh64;

use index::ArchiveIndex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    DesignData,
    Lua,
}

impl ArchiveKind {
    fn manifest_file(self) -> &'static str {
        match self {
            Self::DesignData => "M_DesignV.bytes",
            Self::Lua => "M_LuaV.bytes",
        }
    }

    fn index_prefix(self) -> &'static str {
        match self {
            Self::DesignData => "DesignV_",
            Self::Lua => "LuaV_",
        }
    }

    /// Updates downloaded into `Persistent` replace the files installed in `StreamingAssets`, so it comes first.
    fn folders(self) -> [&'static str; 2] {
        match self {
            Self::DesignData => [
                "StarRail_Data/Persistent/DesignData/Windows",
                "StarRail_Data/StreamingAssets/DesignData/Windows",
            ],
            Self::Lua => [
                "StarRail_Data/Persistent/Lua/Windows",
                "StarRail_Data/StreamingAssets/Lua/Windows",
            ],
        }
    }
}

pub struct Archive {
    locations: HashMap<u64, Location>,
}

struct Location {
    data_file: PathBuf,
    offset: u64,
    size: usize,
}

pub fn path_hash(game_path: &str) -> u64 {
    xxh64(game_path.as_bytes(), 0)
}

impl Archive {
    pub(crate) fn open(game_directory: &Path, kind: ArchiveKind) -> Result<Self> {
        let mut locations = HashMap::new();
        let manifest_file = kind.manifest_file();

        for folder in kind.folders().map(|relative| game_directory.join(relative)) {
            if !folder.join(manifest_file).is_file() {
                continue;
            }

            for (path_hash, location) in read_folder(&folder, kind)? {
                locations.entry(path_hash).or_insert(location);
            }
        }

        if locations.is_empty() {
            bail!("no {manifest_file} under {}", game_directory.display());
        }

        Ok(Self { locations })
    }

    pub fn file_count(&self) -> usize {
        self.locations.len()
    }

    pub fn contains(&self, game_path: &str) -> bool {
        self.locations.contains_key(&path_hash(game_path))
    }

    pub fn size(&self, game_path: &str) -> Option<usize> {
        self.locations.get(&path_hash(game_path)).map(|location| location.size)
    }

    pub fn read(&self, game_path: &str) -> Result<Option<Vec<u8>>> {
        let Some(location) = self.locations.get(&path_hash(game_path)) else {
            return Ok(None);
        };

        let read = || -> Result<Vec<u8>> {
            let mut file = File::open(&location.data_file)?;
            file.seek(SeekFrom::Start(location.offset))?;

            let mut bytes = vec![0; location.size];
            file.read_exact(&mut bytes)?;

            Ok(bytes)
        };

        read()
            .with_context(|| format!("cannot read {game_path} from {}", location.data_file.display()))
            .map(Some)
    }
}

fn read_folder(folder: &Path, kind: ArchiveKind) -> Result<Vec<(u64, Location)>> {
    let manifest_path = folder.join(kind.manifest_file());
    let manifest = fs::read(&manifest_path).with_context(|| format!("cannot read {}", manifest_path.display()))?;
    let index_path = folder.join(index::index_file_name(&manifest, kind.index_prefix())?);
    let index_bytes = fs::read(&index_path).with_context(|| format!("cannot read {}", index_path.display()))?;
    let index = ArchiveIndex::parse(&index_bytes).with_context(|| format!("cannot parse {}", index_path.display()))?;
    let data_paths = data_file_paths(folder)?;

    let mut locations = Vec::new();
    for data_file in index.data_files {
        let Some(data_path) = data_paths.get(&data_file.file_name) else {
            continue;
        };

        locations.extend(data_file.entries.into_iter().map(|entry| {
            let location = Location {
                data_file: data_path.clone(),
                offset: u64::from(entry.offset),
                size: entry.size as usize,
            };

            (entry.path_hash, location)
        }));
    }

    Ok(locations)
}

fn data_file_paths(folder: &Path) -> Result<HashMap<String, PathBuf>> {
    let mut paths = HashMap::new();
    let mut pending = vec![folder.to_path_buf()];

    while let Some(current) = pending.pop() {
        let entries = fs::read_dir(&current).with_context(|| format!("cannot list {}", current.display()))?;

        for entry in entries {
            let path = entry?.path();
            if path.is_dir() && current == folder {
                pending.push(path);
                continue;
            }

            if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
                paths.insert(name.to_owned(), path);
            }
        }
    }

    Ok(paths)
}
