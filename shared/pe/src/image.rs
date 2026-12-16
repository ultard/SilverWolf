use std::fmt;

use crate::Pattern;

const DOS_MAGIC: &[u8; 2] = b"MZ";
const PE_SIGNATURE: &[u8; 4] = b"PE\0\0";

const NEW_HEADER_OFFSET_FIELD: usize = 0x3C;
const COFF_HEADER_SIZE: usize = 20;
const SECTION_HEADER_SIZE: usize = 40;

const OPTIONAL_HEADER_MAGIC_PE32_PLUS: u16 = 0x20B;
const SECTION_CHARACTERISTIC_EXECUTE: u32 = 0x2000_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    File,
    Mapped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeError {
    Malformed(&'static str),
    Not64Bit,
}

impl fmt::Display for PeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed(reason) => write!(formatter, "not a PE image: {reason}"),
            Self::Not64Bit => formatter.write_str("only 64-bit PE images are supported"),
        }
    }
}

impl std::error::Error for PeError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub virtual_address: u32,
    pub virtual_size: u32,
    pub raw_offset: u32,
    pub raw_size: u32,
    pub characteristics: u32,
}

impl Section {
    pub fn is_executable(&self) -> bool {
        self.characteristics & SECTION_CHARACTERISTIC_EXECUTE != 0
    }

    pub fn contains_rva(&self, rva: u32) -> bool {
        let size = self.virtual_size.max(self.raw_size);

        rva >= self.virtual_address && rva - self.virtual_address < size
    }
}

#[derive(Debug, Clone)]
pub struct Image<'a> {
    bytes: &'a [u8],
    layout: Layout,
    image_base: u64,
    time_date_stamp: u32,
    size_of_image: u32,
    sections: Vec<Section>,
}

impl<'a> Image<'a> {
    pub fn parse(bytes: &'a [u8], layout: Layout) -> Result<Self, PeError> {
        if bytes.get(..2) != Some(DOS_MAGIC.as_slice()) {
            return Err(PeError::Malformed("no MZ header"));
        }

        let nt_offset = read_u32(bytes, NEW_HEADER_OFFSET_FIELD).ok_or(PeError::Malformed("truncated DOS header"))?;
        let nt_offset = nt_offset as usize;

        if bytes.get(nt_offset..nt_offset + 4) != Some(PE_SIGNATURE.as_slice()) {
            return Err(PeError::Malformed("no PE signature"));
        }

        let coff = nt_offset + 4;
        let section_count = read_u16(bytes, coff + 2).ok_or(PeError::Malformed("truncated COFF header"))?;
        let time_date_stamp = read_u32(bytes, coff + 4).ok_or(PeError::Malformed("truncated COFF header"))?;

        let optional_header_size = read_u16(bytes, coff + 16).ok_or(PeError::Malformed("truncated COFF header"))?;
        let optional_header = coff + COFF_HEADER_SIZE;

        let magic = read_u16(bytes, optional_header).ok_or(PeError::Malformed("truncated optional header"))?;

        if magic != OPTIONAL_HEADER_MAGIC_PE32_PLUS {
            return Err(PeError::Not64Bit);
        }

        let image_base =
            read_u64(bytes, optional_header + 24).ok_or(PeError::Malformed("truncated optional header"))?;
        let size_of_image =
            read_u32(bytes, optional_header + 56).ok_or(PeError::Malformed("truncated optional header"))?;

        let section_table = optional_header + usize::from(optional_header_size);
        let sections = (0..usize::from(section_count))
            .map(|index| read_section(bytes, section_table + index * SECTION_HEADER_SIZE))
            .collect::<Option<Vec<_>>>()
            .ok_or(PeError::Malformed("truncated section table"))?;

        Ok(Self {
            bytes,
            layout,
            image_base,
            time_date_stamp,
            size_of_image,
            sections,
        })
    }

    pub fn image_base(&self) -> u64 {
        self.image_base
    }

    pub fn time_date_stamp(&self) -> u32 {
        self.time_date_stamp
    }

    pub fn size_of_image(&self) -> u32 {
        self.size_of_image
    }

    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    pub fn section_bytes(&self, section: &Section) -> &'a [u8] {
        let (start, size) = match self.layout {
            Layout::File => (section.raw_offset, section.raw_size),
            Layout::Mapped => (section.virtual_address, section.virtual_size.max(section.raw_size)),
        };

        let start = (start as usize).min(self.bytes.len());
        let end = start.saturating_add(size as usize).min(self.bytes.len());

        &self.bytes[start..end]
    }

    pub fn rva_to_offset(&self, rva: u32) -> Option<usize> {
        if self.layout == Layout::Mapped {
            return Some(rva as usize).filter(|&offset| offset < self.bytes.len());
        }

        let section = self.sections.iter().find(|section| section.contains_rva(rva))?;
        let offset_in_section = rva - section.virtual_address;

        if offset_in_section >= section.raw_size {
            return None;
        }

        Some((section.raw_offset + offset_in_section) as usize).filter(|&offset| offset < self.bytes.len())
    }

    pub fn bytes_at(&self, rva: u32, length: usize) -> Option<&'a [u8]> {
        let offset = self.rva_to_offset(rva)?;

        self.bytes.get(offset..offset.checked_add(length)?)
    }

    pub fn read_u8(&self, rva: u32) -> Option<u8> {
        self.bytes_at(rva, 1).map(|bytes| bytes[0])
    }

    pub fn read_u32(&self, rva: u32) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes_at(rva, 4)?.try_into().ok()?))
    }

    pub fn read_u64(&self, rva: u32) -> Option<u64> {
        Some(u64::from_le_bytes(self.bytes_at(rva, 8)?.try_into().ok()?))
    }

    /// The rva of a virtual address inside the image.
    pub fn rva_of(&self, va: u64) -> Option<u32> {
        u32::try_from(va.checked_sub(self.image_base)?).ok()
    }

    /// The rva a pointer stored at `rva` points to.
    pub fn read_pointer(&self, rva: u32) -> Option<u32> {
        self.rva_of(self.read_u64(rva)?)
    }

    /// Up to `max_length` bytes from `rva` to the end of its section.
    pub fn bytes_in_section(&self, rva: u32, max_length: usize) -> Option<&'a [u8]> {
        let section = self.sections.iter().find(|section| section.contains_rva(rva))?;
        let section_bytes = self.section_bytes(section);

        let start = (rva - section.virtual_address) as usize;
        let end = section_bytes.len().min(start.saturating_add(max_length));

        section_bytes.get(start..end)
    }

    pub fn find_in_code(&self, pattern: &Pattern) -> Option<u32> {
        self.find_all_in_code(pattern).next()
    }

    pub fn find_all_in_code<'p>(&'p self, pattern: &'p Pattern) -> impl Iterator<Item = u32> + 'p {
        self.sections
            .iter()
            .filter(|section| section.is_executable())
            .flat_map(move |section| {
                pattern
                    .find_all(self.section_bytes(section))
                    .filter_map(|offset| u32::try_from(offset).ok())
                    .map(|offset| section.virtual_address + offset)
            })
    }

    pub fn rip_target(&self, instruction_rva: u32, displacement_offset: u32, instruction_length: u32) -> Option<u32> {
        let displacement_bytes = self.bytes_at(instruction_rva.checked_add(displacement_offset)?, 4)?;
        let displacement = i32::from_le_bytes(displacement_bytes.try_into().ok()?);
        let next_instruction = instruction_rva.checked_add(instruction_length)?;

        next_instruction.checked_add_signed(displacement)
    }
}

fn read_section(bytes: &[u8], offset: usize) -> Option<Section> {
    let name_bytes = bytes.get(offset..offset + 8)?;
    let name_length = name_bytes.iter().position(|&byte| byte == 0).unwrap_or(8);

    Some(Section {
        name: String::from_utf8_lossy(&name_bytes[..name_length]).into_owned(),
        virtual_size: read_u32(bytes, offset + 8)?,
        virtual_address: read_u32(bytes, offset + 12)?,
        raw_size: read_u32(bytes, offset + 16)?,
        raw_offset: read_u32(bytes, offset + 20)?,
        characteristics: read_u32(bytes, offset + 36)?,
    })
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(offset..offset + 2)?.try_into().ok()?))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(offset..offset + 4)?.try_into().ok()?))
}

fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(offset..offset + 8)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT_RVA: u32 = 0x1000;
    const TEXT_FILE_OFFSET: u32 = 0x200;

    /// A PE32+ image with one executable `.text` section holding `code`.
    fn image_with_code(code: &[u8]) -> Vec<u8> {
        let nt_offset = 0x40;
        let optional_header_size: u16 = 0xF0;
        let section_table = nt_offset + 4 + COFF_HEADER_SIZE + usize::from(optional_header_size);
        let mut bytes = vec![0; TEXT_FILE_OFFSET as usize];

        bytes[..2].copy_from_slice(DOS_MAGIC);
        bytes[NEW_HEADER_OFFSET_FIELD..NEW_HEADER_OFFSET_FIELD + 4].copy_from_slice(&(nt_offset as u32).to_le_bytes());
        bytes[nt_offset..nt_offset + 4].copy_from_slice(PE_SIGNATURE);
        bytes[nt_offset + 6..nt_offset + 8].copy_from_slice(&1u16.to_le_bytes());
        bytes[nt_offset + 8..nt_offset + 12].copy_from_slice(&0x6543_2100u32.to_le_bytes());
        bytes[nt_offset + 20..nt_offset + 22].copy_from_slice(&optional_header_size.to_le_bytes());

        let optional_header = nt_offset + 4 + COFF_HEADER_SIZE;
        bytes[optional_header..optional_header + 2].copy_from_slice(&OPTIONAL_HEADER_MAGIC_PE32_PLUS.to_le_bytes());
        bytes[optional_header + 24..optional_header + 32].copy_from_slice(&0x1_8000_0000u64.to_le_bytes());
        bytes[optional_header + 56..optional_header + 60].copy_from_slice(&0x2000u32.to_le_bytes());

        let section = section_table;
        let code_size = code.len() as u32;
        bytes[section..section + 5].copy_from_slice(b".text");
        bytes[section + 8..section + 12].copy_from_slice(&code_size.to_le_bytes());
        bytes[section + 12..section + 16].copy_from_slice(&TEXT_RVA.to_le_bytes());
        bytes[section + 16..section + 20].copy_from_slice(&code_size.to_le_bytes());
        bytes[section + 20..section + 24].copy_from_slice(&TEXT_FILE_OFFSET.to_le_bytes());
        bytes[section + 36..section + 40].copy_from_slice(&SECTION_CHARACTERISTIC_EXECUTE.to_le_bytes());

        bytes.extend_from_slice(code);

        bytes
    }

    #[test]
    fn reads_headers_and_sections() {
        let bytes = image_with_code(&[0xC3]);
        let image = Image::parse(&bytes, Layout::File).unwrap();

        assert_eq!(image.image_base(), 0x1_8000_0000);
        assert_eq!(image.time_date_stamp(), 0x6543_2100);
        assert_eq!(image.size_of_image(), 0x2000);
        assert_eq!(image.sections().len(), 1);
        assert_eq!(image.sections()[0].name, ".text");
        assert!(image.sections()[0].is_executable());
        assert_eq!(image.rva_to_offset(TEXT_RVA), Some(TEXT_FILE_OFFSET as usize));
        assert_eq!(image.rva_to_offset(TEXT_RVA + 1), None);
    }

    #[test]
    fn reads_values_and_pointers_by_rva() {
        let mut code = vec![0x90; 8];
        code.extend_from_slice(&(0x1_8000_0000u64 + 0x1234).to_le_bytes());
        let bytes = image_with_code(&code);
        let image = Image::parse(&bytes, Layout::File).unwrap();

        assert_eq!(image.read_u8(TEXT_RVA), Some(0x90));
        assert_eq!(image.read_u32(TEXT_RVA), Some(0x9090_9090));
        assert_eq!(image.read_pointer(TEXT_RVA + 8), Some(0x1234));
        assert_eq!(image.read_u64(TEXT_RVA + 12), None);
        assert_eq!(image.bytes_in_section(TEXT_RVA + 4, 100).map(<[u8]>::len), Some(12));
    }

    #[test]
    fn finds_every_match_in_code() {
        let bytes = image_with_code(&[0x90, 0xC3, 0x90, 0xC3]);
        let image = Image::parse(&bytes, Layout::File).unwrap();
        let pattern = Pattern::parse("90 C3").unwrap();

        assert_eq!(
            image.find_all_in_code(&pattern).collect::<Vec<_>>(),
            [TEXT_RVA, TEXT_RVA + 2]
        );
    }

    #[test]
    fn rejects_non_pe_bytes() {
        assert_eq!(
            Image::parse(b"not a pe", Layout::File).unwrap_err(),
            PeError::Malformed("no MZ header")
        );
    }
}
