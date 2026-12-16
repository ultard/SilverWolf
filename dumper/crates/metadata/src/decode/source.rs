use anyhow::{Context, Result};

use pe::Image;

use crate::decrypt::{Entry, Header, strings};

pub(super) struct Source<'a> {
    pub image: &'a Image<'a>,
    pub global: &'a [u8],
    pub payload_offset: usize,
    pub startup: &'a [u8],
    pub header: Header,
}

impl<'a> Source<'a> {
    pub fn payload_entry(&self, table: &str, table_offset: u32, index: u32, entry_size: usize) -> Result<Entry<'a>> {
        let start = self.payload_offset + table_offset as usize + index as usize * entry_size;

        self.global
            .get(start..start + entry_size)
            .map(Entry::new)
            .with_context(|| format!("{table} entry {index} lies outside global-metadata.dat"))
    }

    pub fn startup_entry(&self, table: &str, table_offset: u32, index: u32, entry_size: usize) -> Result<Entry<'a>> {
        let start = table_offset as usize + index as usize * entry_size;

        self.startup
            .get(start..start + entry_size)
            .map(Entry::new)
            .with_context(|| format!("{table} entry {index} lies outside startup-metadata.dat"))
    }

    pub fn payload_u32(&self, offset: usize) -> Option<u32> {
        let start = self.payload_offset + offset;
        let bytes = self.global.get(start..start + 4)?;

        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    }

    pub fn payload_bytes(&self, offset: usize, length: usize) -> Option<&'a [u8]> {
        let start = self.payload_offset.checked_add(offset)?;

        self.global.get(start..start.checked_add(length)?)
    }

    pub fn string(&self, index: u32) -> Result<String> {
        let Some(span) = strings::locate(index) else {
            return Ok(String::new());
        };
        let encrypted_length = span.length.div_ceil(8) * 8;
        let encrypted = self
            .payload_bytes(self.header.strings as usize + span.offset as usize, encrypted_length)
            .with_context(|| format!("string {index:#x} lies outside global-metadata.dat"))?;
        let plain = strings::keystream(span.offset).decrypt(encrypted, span.length);

        Ok(String::from_utf8_lossy(&plain).into_owned())
    }

    pub fn pointer(&self, what: &str, rva: u32) -> Result<u32> {
        self.image
            .read_pointer(rva)
            .with_context(|| format!("{what} at rva {rva:#x} points outside GameAssembly.dll"))
    }
}
