#[derive(Clone, Copy)]
pub(crate) struct Entry<'a> {
    bytes: &'a [u8],
}

impl<'a> Entry<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    pub fn u8(self, offset: usize) -> u8 {
        self.bytes[offset]
    }

    pub fn u16(self, offset: usize) -> u16 {
        u16::from_le_bytes([self.bytes[offset], self.bytes[offset + 1]])
    }

    pub fn u32(self, offset: usize) -> u32 {
        u32::from_le_bytes([
            self.bytes[offset],
            self.bytes[offset + 1],
            self.bytes[offset + 2],
            self.bytes[offset + 3],
        ])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Keystream {
    pub start: u64,
    pub step: u64,
}

impl Keystream {
    pub fn decrypt(self, encrypted: &[u8], length: usize) -> Vec<u8> {
        let mut key = self.start;
        let mut plain = Vec::with_capacity(encrypted.len());

        for block in encrypted.chunks(8) {
            let key_bytes = key.to_le_bytes();

            plain.extend(block.iter().zip(key_bytes).map(|(byte, key_byte)| byte ^ key_byte));
            key = key.wrapping_add(self.step);
        }

        plain.truncate(length);

        plain
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keystream_steps_every_eight_bytes() {
        let keystream = Keystream {
            start: 0x0101_0101_0101_0101,
            step: 0x0101_0101_0101_0101,
        };
        let encrypted = [0x01; 10];

        assert_eq!(keystream.decrypt(&encrypted, 9), [0, 0, 0, 0, 0, 0, 0, 0, 0x03]);
    }

    #[test]
    fn entry_reads_little_endian() {
        let entry = Entry::new(&[0x78, 0x56, 0x34, 0x12, 0xFF]);

        assert_eq!(entry.u32(0), 0x1234_5678);
        assert_eq!(entry.u16(3), 0xFF12);
        assert_eq!(entry.u8(4), 0xFF);
    }
}
