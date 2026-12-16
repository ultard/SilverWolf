use anyhow::{Context, Result, bail};

use crate::{MAGIC, MissedPackets, Record, Session, SessionInfo};

const LENGTH_PREFIX: usize = size_of::<u32>();

pub fn read_session(bytes: &[u8]) -> Result<Session> {
    let Some(rest) = bytes.strip_prefix(MAGIC) else {
        bail!("not a SilverWolf session");
    };

    let mut records = Records { rest };
    let header = records.next().context("the session has no header")?;
    let mut session = Session {
        info: postcard::from_bytes::<SessionInfo>(header).context("the session header is corrupt")?,
        packets: Vec::new(),
        missed: MissedPackets::default(),
        is_truncated: false,
    };

    for record in records.by_ref() {
        match postcard::from_bytes(record).context("a session record is corrupt")? {
            Record::Packet(packet) => session.packets.push(packet),
            Record::Missed(missed) => session.missed = missed,
        }
    }

    session.is_truncated = !records.rest.is_empty();

    Ok(session)
}

struct Records<'a> {
    rest: &'a [u8],
}

impl<'a> Iterator for Records<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        let (length, rest) = self.rest.split_first_chunk::<LENGTH_PREFIX>()?;
        let length = u32::from_le_bytes(*length) as usize;
        let record = rest.get(..length)?;

        self.rest = &rest[length..];

        Some(record)
    }
}
