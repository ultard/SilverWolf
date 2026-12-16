use anyhow::{Context, Result, bail};

const SUPPORTED_VERSIONS: [u8; 2] = [3, 4];
const FIRST_TYPED_VERSION: u8 = 4;
/// A chunk that failed to compile holds version 0 and the compiler's error message.
const ERROR_VERSION: u8 = 0;
/// Types version 3 adds a table of userdata type names after the strings.
const USERDATA_TYPES_VERSION: u8 = 3;

#[derive(Debug, Clone)]
pub struct Chunk {
    pub version: u8,
    pub strings: Vec<Vec<u8>>,
    pub functions: Vec<Function>,
    pub main_function: usize,
}

#[derive(Debug, Clone)]
pub struct Function {
    pub max_stack_size: u8,
    pub parameter_count: u8,
    pub upvalue_count: u8,
    pub is_vararg: bool,
    pub code: Vec<u32>,
    pub constants: Vec<Constant>,
    pub children: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Constant {
    Nil,
    Boolean(bool),
    Number(f64),
    String(usize),
    Import(u32),
    Table(Vec<usize>),
    Closure(usize),
    Vector([f32; 4]),
}

/// An import packs up to three constant indexes of 10 bits each under a count in the top two bits.
const IMPORT_COUNT_SHIFT: u32 = 30;
const IMPORT_INDEX_BITS: u32 = 10;
const IMPORT_INDEX_MASK: u32 = (1 << IMPORT_INDEX_BITS) - 1;

pub fn import_constants(import: u32) -> impl Iterator<Item = usize> {
    let count = import >> IMPORT_COUNT_SHIFT;

    (0..count).map(move |position| ((import >> (IMPORT_INDEX_BITS * (2 - position))) & IMPORT_INDEX_MASK) as usize)
}

impl Chunk {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut reader = ChunkReader { bytes, position: 0 };

        let version = reader.u8()?;
        if version == ERROR_VERSION {
            let message = String::from_utf8_lossy(&bytes[1..]);
            bail!("the script failed to compile: {}", message.trim_end_matches('\0'));
        }

        if !SUPPORTED_VERSIONS.contains(&version) {
            bail!("unsupported Luau bytecode version {version}");
        }

        let types_version = if version >= FIRST_TYPED_VERSION {
            reader.u8()?
        } else {
            0
        };
        let strings = read_strings(&mut reader)?;

        if types_version == USERDATA_TYPES_VERSION {
            skip_userdata_types(&mut reader)?;
        }

        let function_count = reader.count()?;
        let functions = (0..function_count)
            .map(|_| read_function(&mut reader, version, strings.len()))
            .collect::<Result<Vec<_>>>()?;

        let main_function = reader.count()?;
        if main_function >= functions.len() {
            bail!(
                "the main function {main_function} is past the {} functions",
                functions.len()
            );
        }

        Ok(Self {
            version,
            strings,
            functions,
            main_function,
        })
    }

    pub fn string(&self, index: usize) -> &[u8] {
        &self.strings[index]
    }
}

fn read_strings(reader: &mut ChunkReader) -> Result<Vec<Vec<u8>>> {
    let count = reader.count()?;

    (0..count)
        .map(|_| {
            let length = reader.count()?;
            Ok(reader.take(length)?.to_vec())
        })
        .collect()
}

fn skip_userdata_types(reader: &mut ChunkReader) -> Result<()> {
    while reader.u8()? != 0 {
        reader.count()?;
    }

    Ok(())
}

fn read_function(reader: &mut ChunkReader, version: u8, string_count: usize) -> Result<Function> {
    let max_stack_size = reader.u8()?;
    let parameter_count = reader.u8()?;
    let upvalue_count = reader.u8()?;
    let is_vararg = reader.u8()? != 0;

    if version >= FIRST_TYPED_VERSION {
        let _flags = reader.u8()?;
        let type_info_length = reader.count()?;
        reader.take(type_info_length)?;
    }

    let code_length = reader.count()?;
    let code = (0..code_length).map(|_| reader.u32()).collect::<Result<Vec<_>>>()?;

    let constant_count = reader.count()?;
    let constants = (0..constant_count)
        .map(|_| read_constant(reader, string_count))
        .collect::<Result<Vec<_>>>()?;

    let child_count = reader.count()?;
    let children = (0..child_count).map(|_| reader.count()).collect::<Result<Vec<_>>>()?;

    let _line_defined = reader.count()?;
    let _debug_name = string_reference(reader.count()?, string_count)?;

    skip_line_info(reader, code_length)?;
    skip_debug_info(reader)?;

    Ok(Function {
        max_stack_size,
        parameter_count,
        upvalue_count,
        is_vararg,
        code,
        constants,
        children,
    })
}

fn read_constant(reader: &mut ChunkReader, string_count: usize) -> Result<Constant> {
    let constant = match reader.u8()? {
        0 => Constant::Nil,
        1 => Constant::Boolean(reader.u8()? != 0),
        2 => Constant::Number(f64::from_le_bytes(reader.take(8)?.try_into()?)),
        3 => {
            let reference = reader.count()?;
            let index = string_reference(reference, string_count)?.context("a string constant names no string")?;

            Constant::String(index)
        }
        4 => Constant::Import(reader.u32()?),
        5 => {
            let key_count = reader.count()?;
            Constant::Table((0..key_count).map(|_| reader.count()).collect::<Result<Vec<_>>>()?)
        }
        6 => Constant::Closure(reader.count()?),
        7 => {
            let mut components = [0.0; 4];
            for component in &mut components {
                *component = f32::from_bits(reader.u32()?);
            }

            Constant::Vector(components)
        }
        other => bail!("unknown constant kind {other}"),
    };

    Ok(constant)
}

/// Strings are numbered from 1; 0 means no string.
fn string_reference(reference: usize, string_count: usize) -> Result<Option<usize>> {
    if reference == 0 {
        return Ok(None);
    }

    if reference > string_count {
        bail!("string {reference} is past the {string_count} strings of the chunk");
    }

    Ok(Some(reference - 1))
}

fn skip_line_info(reader: &mut ChunkReader, code_length: usize) -> Result<()> {
    if reader.u8()? == 0 {
        return Ok(());
    }

    let line_gap_log2 = reader.u8()?;
    let interval_count = (code_length.saturating_sub(1) >> line_gap_log2) + 1;

    reader.take(code_length)?;
    reader.take(interval_count * 4)?;

    Ok(())
}

fn skip_debug_info(reader: &mut ChunkReader) -> Result<()> {
    if reader.u8()? == 0 {
        return Ok(());
    }

    let local_count = reader.count()?;
    for _ in 0..local_count {
        let _name = reader.count()?;
        let _start = reader.count()?;
        let _end = reader.count()?;
        let _register = reader.u8()?;
    }

    let upvalue_count = reader.count()?;
    for _ in 0..upvalue_count {
        let _name = reader.count()?;
    }

    Ok(())
}

struct ChunkReader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl ChunkReader<'_> {
    fn take(&mut self, length: usize) -> Result<&[u8]> {
        let end = self.position.checked_add(length).context("a length overflows")?;
        let taken = self
            .bytes
            .get(self.position..end)
            .with_context(|| format!("the chunk ends at {} inside a record", self.bytes.len()))?;
        self.position = end;

        Ok(taken)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }

    fn count(&mut self) -> Result<usize> {
        let mut value = 0usize;

        for shift in (0..usize::BITS).step_by(7) {
            let byte = self.u8()?;
            value |= usize::from(byte & 0x7f) << shift;

            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }

        bail!("a variable-length integer at {} does not end", self.position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_minimal_chunk_parses() {
        let bytes = [
            4, 1, // version, types version
            1, 5, b'p', b'r', b'i', b'n', b't', // one string
            1,    // one function
            2, 0, 0, 1, 0, 0, // stack, parameters, upvalues, vararg, flags, no type info
            1, 0x16, 0x00, 0x01, 0x00, // one instruction
            1, 3, 1, // one constant: string 1
            0, 0, 1, // no children, line, debug name 1
            0, 0, // no line or debug info
            0, // main function
        ];

        let chunk = Chunk::parse(&bytes).unwrap();
        let function = &chunk.functions[chunk.main_function];

        assert_eq!(chunk.strings, [b"print"]);
        assert_eq!(function.code, [0x0001_0016]);
        assert!(matches!(function.constants[..], [Constant::String(0)]));
    }

    #[test]
    fn a_failed_compile_reports_its_message() {
        let error = Chunk::parse(b"\0syntax error\0").err().unwrap();

        assert!(error.to_string().contains("syntax error"));
    }

    #[test]
    fn an_import_lists_its_constants_outermost_first() {
        let import = (3 << 30) | (1 << 20) | (2 << 10) | 3;

        assert_eq!(import_constants(import).collect::<Vec<_>>(), [1, 2, 3]);
    }
}
