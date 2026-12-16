use anyhow::{Context, Result};
use serde::Deserialize;

use install::Archive;

use crate::chunk::Chunk;

const SCRIPT_LIST_PATH: &str = "BakedLua/AllLuaPathInfo.bytes";
const SCRIPT_ROOT: &str = "BakedLua/";
const SCRIPT_EXTENSION: &str = ".bytes";

pub struct LuaScripts {
    archive: Archive,
    paths: Vec<String>,
}

#[derive(Deserialize)]
struct ScriptListEntry {
    #[serde(rename = "Path")]
    path: String,
}

impl LuaScripts {
    pub fn new(archive: Archive) -> Result<Self> {
        let list = archive
            .read(SCRIPT_LIST_PATH)?
            .with_context(|| format!("the Lua archive has no {SCRIPT_LIST_PATH}"))?;
        let paths = String::from_utf8(list)
            .with_context(|| format!("{SCRIPT_LIST_PATH} is not UTF-8"))?
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str::<ScriptListEntry>(line).map(|entry| entry.path))
            .collect::<Result<Vec<_>, _>>()
            .with_context(|| format!("cannot parse {SCRIPT_LIST_PATH}"))?;

        Ok(Self { archive, paths })
    }

    pub fn paths(&self) -> &[String] {
        &self.paths
    }

    pub fn read(&self, path: &str) -> Result<Chunk> {
        let game_path = format!("{SCRIPT_ROOT}{path}{SCRIPT_EXTENSION}");
        let bytes = self
            .archive
            .read(&game_path)?
            .with_context(|| format!("the Lua archive has no {game_path}"))?;

        Chunk::parse(&bytes).with_context(|| format!("cannot parse {game_path}"))
    }
}
