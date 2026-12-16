use std::collections::HashSet;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow};
use session::{Direction, MissedPackets, Packet, SessionInfo, SessionWriter};

const QUEUE_CAPACITY: usize = 8192;
const FLUSH_INTERVAL: Duration = Duration::from_secs(1);

type FileWriter = SessionWriter<BufWriter<File>>;

static QUEUE: OnceLock<SyncSender<Packet>> = OnceLock::new();
static WRITER: Mutex<Option<FileWriter>> = Mutex::new(None);

static NEXT_PACKET_ID: AtomicU64 = AtomicU64::new(0);
static DROPPED_PACKETS: AtomicU64 = AtomicU64::new(0);
static UNREADABLE_PACKETS: AtomicU64 = AtomicU64::new(0);

pub struct Recording {
    receiver: Receiver<Packet>,
    path: PathBuf,
}

pub fn start(folder: &Path, info: &SessionInfo) -> Result<Recording> {
    let path = folder.join(session::file_name(info.started_ms));

    fs::create_dir_all(folder).with_context(|| format!("cannot create {}", folder.display()))?;

    let file = File::create(&path).with_context(|| format!("cannot create {}", path.display()))?;
    let writer = SessionWriter::new(BufWriter::new(file), info)?;
    let (sender, receiver) = mpsc::sync_channel(QUEUE_CAPACITY);

    QUEUE.set(sender).map_err(|_| anyhow!("the recording started twice"))?;
    *WRITER.lock().unwrap_or_else(PoisonError::into_inner) = Some(writer);

    Ok(Recording { receiver, path })
}

impl Recording {
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes the packets the hooks queue until writing fails.
    pub fn run(self) -> Result<()> {
        let mut logged_directions = HashSet::new();
        let mut last_flush = Instant::now();

        loop {
            if let Ok(packet) = self.receiver.recv_timeout(FLUSH_INTERVAL) {
                with_writer(|writer| writer.packet(&packet))?;
                log_first(&mut logged_directions, &packet);
            }

            if last_flush.elapsed() < FLUSH_INTERVAL {
                continue;
            }

            with_writer(|writer| {
                writer.missed(missed())?;
                writer.flush()
            })?;
            last_flush = Instant::now();
        }
    }
}

pub fn record(direction: Direction, cmd_id: u16, head: &[u8], body: &[u8]) {
    let Some(queue) = QUEUE.get() else { return };
    let packet = Packet {
        id: NEXT_PACKET_ID.fetch_add(1, Ordering::Relaxed),
        cmd_id: u32::from(cmd_id),
        direction,
        ts_ms: now_ms(),
        head: head.to_vec(),
        body: body.to_vec(),
        intercept_id: None,
        is_injected: false,
    };

    if queue.try_send(packet).is_err() {
        DROPPED_PACKETS.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn count_unreadable() {
    UNREADABLE_PACKETS.fetch_add(1, Ordering::Relaxed);
}

/// The other threads are gone when the process detaches the agent, so a writer one of them held stays locked and
/// is left as it is.
pub fn flush_on_exit() {
    let Ok(mut writer) = WRITER.try_lock() else { return };
    let Some(writer) = writer.as_mut() else { return };

    let _ = writer.missed(missed()).and_then(|()| writer.flush());
}

pub fn now_ms() -> u64 {
    let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();

    u64::try_from(since_epoch.as_millis()).unwrap_or(u64::MAX)
}

fn with_writer(write: impl FnOnce(&mut FileWriter) -> Result<()>) -> Result<()> {
    let mut writer = WRITER.lock().unwrap_or_else(PoisonError::into_inner);
    let writer = writer.as_mut().context("the recording has not started")?;

    write(writer).context("cannot write the session")
}

fn missed() -> MissedPackets {
    MissedPackets {
        dropped: DROPPED_PACKETS.load(Ordering::Relaxed),
        unreadable: UNREADABLE_PACKETS.load(Ordering::Relaxed),
    }
}

fn log_first(logged_directions: &mut HashSet<Direction>, packet: &Packet) {
    if !logged_directions.insert(packet.direction) {
        return;
    }

    let direction = match packet.direction {
        Direction::Out => "sent",
        Direction::In => "received",
    };

    log::info!("the first {direction} packet is recorded: cmd {}", packet.cmd_id);
}

#[cfg(test)]
mod tests {
    use std::fs;

    use session::{Direction, SessionInfo};

    use super::{count_unreadable, flush_on_exit, record, start, with_writer};

    #[test]
    fn a_recording_reads_back_as_a_session() {
        let folder = std::env::temp_dir().join(format!("silverwolf-agent-test-{}", std::process::id()));
        let info = SessionInfo {
            started_ms: 1000,
            client_build: Some(42),
        };
        let recording = start(&folder, &info).unwrap();

        record(Direction::Out, 101, &[1], &[2, 3]);
        record(Direction::In, 102, &[], &[4]);
        count_unreadable();

        while let Ok(packet) = recording.receiver.try_recv() {
            with_writer(|writer| writer.packet(&packet)).unwrap();
        }

        flush_on_exit();

        let session = session::load(recording.path()).unwrap();

        fs::remove_dir_all(&folder).unwrap();

        assert_eq!(session.info, info);
        assert_eq!(session.packets.len(), 2);
        assert_eq!(session.packets[0].cmd_id, 101);
        assert_eq!(session.packets[0].body, [2, 3]);
        assert_eq!(session.packets[1].direction, Direction::In);
        assert_eq!(session.missed.unreadable, 1);
        assert!(!session.is_truncated);
    }
}
