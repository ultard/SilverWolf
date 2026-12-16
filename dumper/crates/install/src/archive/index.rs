use anyhow::{Context, Result, bail};

const MANIFEST_INDEX_HASH_OFFSET: usize = 28;
const HASH_LENGTH: usize = 16;
const INDEX_HEADER_LENGTH: usize = 8;

const TAG_ABSENT: u8 = 0x80;
const TAG_PRESENT: u8 = 0x00;

pub struct ArchiveIndex {
    pub data_files: Vec<DataFile>,
}

pub struct DataFile {
    pub file_name: String,
    pub entries: Vec<DataEntry>,
}

pub struct DataEntry {
    pub path_hash: u64,
    pub offset: u32,
    pub size: u32,
}

/// `DesignV_<hash>.bytes`, with the hash the manifest stores as four little-endian words.
pub fn index_file_name(manifest: &[u8], prefix: &str) -> Result<String> {
    let hash = manifest
        .get(MANIFEST_INDEX_HASH_OFFSET..MANIFEST_INDEX_HASH_OFFSET + HASH_LENGTH)
        .context("the manifest is shorter than its header")?;
    let hex: String = hash
        .chunks(4)
        .flat_map(|word| word.iter().rev())
        .map(|byte| format!("{byte:02x}"))
        .collect();

    Ok(format!("{prefix}{hex}.bytes"))
}

impl ArchiveIndex {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut reader = BigEndianReader { bytes, position: 0 };
        reader.take(INDEX_HEADER_LENGTH)?;

        let file_count = reader.u32()?;
        let _entry_count = reader.u32()?;
        let data_files = (0..file_count)
            .map(|_| read_data_file(&mut reader))
            .collect::<Result<Vec<_>>>()?;

        if reader.position != bytes.len() {
            bail!(
                "the index has {} bytes after its last data file",
                bytes.len() - reader.position
            );
        }

        Ok(Self { data_files })
    }
}

fn read_data_file(reader: &mut BigEndianReader) -> Result<DataFile> {
    let _path_hash = reader.u64()?;
    let file_name: String = reader
        .take(HASH_LENGTH)?
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();

    let _size = reader.u64()?;
    let entry_count = reader.u32()?;
    let entries = (0..entry_count)
        .map(|_| {
            Ok(DataEntry {
                path_hash: reader.u64()?,
                size: reader.u32()?,
                offset: reader.u32()?,
            })
        })
        .collect::<Result<Vec<_>>>()?;

    skip_tag(reader)?;

    Ok(DataFile {
        file_name: format!("{file_name}.bytes"),
        entries,
    })
}

fn skip_tag(reader: &mut BigEndianReader) -> Result<()> {
    match reader.u8()? {
        TAG_ABSENT => Ok(()),
        TAG_PRESENT => {
            let length = usize::from(reader.u8()?);
            reader.take(length)?;

            match reader.u8()? {
                TAG_ABSENT => Ok(()),
                other => bail!("a data file tag ends with {other:#04x} instead of {TAG_ABSENT:#04x}"),
            }
        }
        other => bail!("unknown data file tag marker {other:#04x}"),
    }
}

struct BigEndianReader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> BigEndianReader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8]> {
        let end = self.position + length;
        let taken = self
            .bytes
            .get(self.position..end)
            .with_context(|| format!("the index ends at {} inside a record", self.bytes.len()))?;
        self.position = end;

        Ok(taken)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into()?))
    }

    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_be_bytes(self.take(8)?.try_into()?))
    }
}
