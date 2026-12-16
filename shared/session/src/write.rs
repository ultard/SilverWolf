use std::io::Write;

use anyhow::{Context, Result};
use serde::Serialize;

use crate::{MAGIC, MissedPackets, Packet, SessionInfo};

/// [`crate::Record`] by reference, which writes the same bytes without copying the packet.
#[derive(Serialize)]
enum RecordRef<'a> {
    Packet(&'a Packet),
    Missed(MissedPackets),
}

pub struct SessionWriter<W: Write> {
    out: W,
    missed: MissedPackets,
}

impl<W: Write> SessionWriter<W> {
    pub fn new(mut out: W, info: &SessionInfo) -> Result<Self> {
        out.write_all(MAGIC)?;
        write_record(&mut out, info)?;

        Ok(Self {
            out,
            missed: MissedPackets::default(),
        })
    }

    pub fn packet(&mut self, packet: &Packet) -> Result<()> {
        write_record(&mut self.out, &RecordRef::Packet(packet))
    }

    pub fn missed(&mut self, missed: MissedPackets) -> Result<()> {
        if missed == self.missed {
            return Ok(());
        }

        self.missed = missed;

        write_record(&mut self.out, &RecordRef::Missed(missed))
    }

    pub fn flush(&mut self) -> Result<()> {
        self.out.flush()?;

        Ok(())
    }

    pub fn into_inner(self) -> W {
        self.out
    }
}

fn write_record(out: &mut impl Write, value: &impl Serialize) -> Result<()> {
    let bytes = postcard::to_allocvec(value)?;
    let length = u32::try_from(bytes.len()).context("the record is too large for a session")?;

    out.write_all(&length.to_le_bytes())?;
    out.write_all(&bytes)?;

    Ok(())
}
