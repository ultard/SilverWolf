//! The capture files the agent writes and the tools read: `SWSESS01`, a header record, then one record per packet. Each
//! record is a little-endian `u32` length and the record in postcard.

mod read;
mod write;

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

pub use read::read_session;
pub use write::SessionWriter;

pub const SESSION_EXTENSION: &str = "session";
pub const SESSIONS_FOLDER: &str = "sessions";

const MAGIC: &[u8; 8] = b"SWSESS01";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub started_ms: u64,
    pub client_build: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Direction {
    Out,
    In,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Packet {
    pub id: u64,
    pub cmd_id: u32,
    pub direction: Direction,
    pub ts_ms: u64,
    pub head: Vec<u8>,
    pub body: Vec<u8>,
    pub intercept_id: Option<u32>,
    pub is_injected: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissedPackets {
    pub dropped: u64,
    pub unreadable: u64,
}

impl MissedPackets {
    pub fn total(self) -> u64 {
        self.dropped + self.unreadable
    }
}

pub struct Session {
    pub info: SessionInfo,
    pub packets: Vec<Packet>,
    pub missed: MissedPackets,
    pub is_truncated: bool,
}

#[derive(Deserialize)]
enum Record {
    Packet(Packet),
    Missed(MissedPackets),
}

pub fn file_name(started_ms: u64) -> String {
    format!("capture-{started_ms}.{SESSION_EXTENSION}")
}

pub fn load(path: &Path) -> Result<Session> {
    let bytes = fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;

    read_session(&bytes).with_context(|| format!("cannot read the session {}", path.display()))
}

pub fn session_paths(folder: &Path) -> Result<Vec<PathBuf>> {
    if !folder.is_dir() {
        return Ok(Vec::new());
    }

    let entries = fs::read_dir(folder).with_context(|| format!("cannot list {}", folder.display()))?;
    let mut paths = entries
        .map(|entry| Ok(entry?.path()))
        .collect::<Result<Vec<PathBuf>>>()?;

    paths.retain(|path| path.is_file() && path.extension().is_some_and(|extension| extension == SESSION_EXTENSION));
    paths.sort();

    Ok(paths)
}
