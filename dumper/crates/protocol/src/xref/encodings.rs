//! The wire encoding of each field, read from the code protoc generated for its message. C# types cannot tell `int32`
//! from `sint32` or `sfixed32`, nor a packed repeated field from an unpacked one, but the code writing them can.
//!
//! `WriteTo` writes each singular field after its tag. The tag store is inlined to a byte store into the output buffer,
//! `mov byte ptr [buffer + position + 20h], tag`, so the tag gives the field number and its wire type. A zigzag varint
//! shows as `sar value, 31` (or 63) before the varint is written. Repeated fields write through a `FieldCodec` the
//! static constructor builds with `FieldCodec.ForType(tag)`, whose tag says whether the field is packed.

use std::collections::HashMap;

use iced_x86::{Decoder, DecoderOptions, Instruction, MemorySize, Mnemonic, OpKind, Register};
use rayon::prelude::*;

use pe::Image;

use crate::report::WireEncoding;

use super::client_classes::{ClientMessage, ClientProtocol};
use super::functions::FunctionTable;

const MAX_FUNCTION_LENGTH: u32 = 0x10000;
/// Where the elements of a managed array start, past its header.
const ARRAY_DATA_OFFSET: i64 = 0x20;
const ZIGZAG_SHIFTS: [u64; 2] = [31, 63];
const VARINT_CONTINUATION: u8 = 0x80;
const WIRE_TYPE_BITS: u32 = 3;
const LENGTH_DELIMITED_WIRE_TYPE: u8 = 2;
const CODED_OUTPUT_STREAM: &str = "Google.Protobuf.CodedOutputStream.";
const FIELD_CODEC_FACTORY: &str = "Google.Protobuf.FieldCodec.For";
const WRITE_RAW_TAG: &str = "WriteRawTag";
const ZIGZAG_WRITERS: [&str; 2] = ["WriteSInt32", "WriteSInt64"];

fn encoding_of_wire_type(wire_type: u8) -> Option<WireEncoding> {
    match wire_type {
        0 => Some(WireEncoding::Varint),
        1 => Some(WireEncoding::Fixed64),
        2 => Some(WireEncoding::LengthDelimited),
        5 => Some(WireEncoding::Fixed32),
        _ => None,
    }
}

fn encoding_of_codec(kind: &str) -> WireEncoding {
    match kind {
        "SInt32" | "SInt64" => WireEncoding::ZigZag,
        "Fixed32" | "SFixed32" | "Float" => WireEncoding::Fixed32,
        "Fixed64" | "SFixed64" | "Double" => WireEncoding::Fixed64,
        "String" | "Bytes" | "Message" | "Group" => WireEncoding::LengthDelimited,
        _ => WireEncoding::Varint,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FieldEncoding {
    pub encoding: WireEncoding,
    pub packed: Option<bool>,
}

pub fn read_encodings(image: &Image<'_>, functions: &FunctionTable, client: &mut ClientProtocol) {
    let encodings: Vec<HashMap<u32, FieldEncoding>> = client
        .messages
        .par_iter()
        .map(|message| message_encodings(image, functions, message))
        .collect();

    for (message, encodings) in client.messages.iter_mut().zip(encodings) {
        for field in &mut message.fields {
            field.encoding = encodings.get(&field.number).copied();
        }
    }
}

fn message_encodings(
    image: &Image<'_>,
    functions: &FunctionTable,
    message: &ClientMessage,
) -> HashMap<u32, FieldEncoding> {
    let mut encodings = HashMap::new();

    if let Some(rva) = message.write_to_rva {
        let instructions = function_instructions(image, functions, rva);
        encodings.extend(singular_encodings(&instructions, functions));
    }

    if let Some(rva) = message.static_constructor_rva {
        let instructions = function_instructions(image, functions, rva);
        encodings.extend(codec_encodings(&instructions, functions));
    }

    encodings
}

fn function_instructions(image: &Image<'_>, functions: &FunctionTable, rva: u32) -> Vec<Instruction> {
    let length = functions.index_of(rva).map_or(MAX_FUNCTION_LENGTH, |index| {
        functions.size_of(index, MAX_FUNCTION_LENGTH)
    });
    let Some(code) = image.bytes_in_section(rva, length as usize) else {
        return Vec::new();
    };

    Decoder::with_ip(64, code, u64::from(rva), DecoderOptions::NONE)
        .into_iter()
        .collect()
}

fn singular_encodings(instructions: &[Instruction], functions: &FunctionTable) -> HashMap<u32, FieldEncoding> {
    let mut encodings = HashMap::new();
    let mut tag = TagBytes::default();
    let mut immediates = Immediates::default();
    let mut current: Option<u32> = None;

    for instruction in instructions {
        let completed = match tag_byte_store(instruction) {
            Some(bytes) => bytes.into_iter().find_map(|byte| tag.push(byte)),
            None => None,
        };
        let completed = completed.or_else(|| {
            let callee = called_name(instruction, functions)?;
            let method = callee.strip_prefix(CODED_OUTPUT_STREAM)?;

            if method.starts_with(WRITE_RAW_TAG) {
                return immediates.raw_tag();
            }

            if ZIGZAG_WRITERS.contains(&method) {
                mark_zigzag(&mut encodings, current);
            }

            None
        });

        if let Some((number, wire_type)) = completed
            && let Some(encoding) = encoding_of_wire_type(wire_type)
        {
            encodings
                .entry(number)
                .or_insert(FieldEncoding { encoding, packed: None });
            current = Some(number);
        }

        if is_zigzag_shift(instruction) {
            mark_zigzag(&mut encodings, current);
        }

        immediates.track(instruction);
    }

    encodings
}

fn mark_zigzag(encodings: &mut HashMap<u32, FieldEncoding>, current: Option<u32>) {
    let Some(field) = current.and_then(|number| encodings.get_mut(&number)) else {
        return;
    };

    if field.encoding == WireEncoding::Varint {
        field.encoding = WireEncoding::ZigZag;
    }
}

fn codec_encodings(instructions: &[Instruction], functions: &FunctionTable) -> HashMap<u32, FieldEncoding> {
    let mut encodings = HashMap::new();
    let mut immediates = Immediates::default();

    for (position, instruction) in instructions.iter().enumerate() {
        let codec_kind = called_name(instruction, functions)
            .and_then(|name| name.strip_prefix(FIELD_CODEC_FACTORY))
            .map(|kind| kind.split('<').next().unwrap_or(kind));

        if let Some(kind) = codec_kind
            && let Some(tag) = immediates.first_argument
            && is_kept_in_static_field(&instructions[position + 1..])
        {
            let (number, wire_type) = split_tag(tag);
            let encoding = encoding_of_codec(kind);
            let is_packed = wire_type == LENGTH_DELIMITED_WIRE_TYPE && encoding != WireEncoding::LengthDelimited;

            encodings.insert(
                number,
                FieldEncoding {
                    encoding,
                    packed: Some(is_packed),
                },
            );
        }

        immediates.track(instruction);
    }

    encodings
}

fn is_kept_in_static_field(following: &[Instruction]) -> bool {
    let [load, store, ..] = following else {
        return false;
    };
    let loads_static_fields =
        load.mnemonic() == Mnemonic::Mov && load.op1_kind() == OpKind::Memory && load.is_ip_rel_memory_operand();
    let stores_result = store.mnemonic() == Mnemonic::Mov
        && store.op0_kind() == OpKind::Memory
        && store.memory_base() == load.op0_register()
        && store.op1_kind() == OpKind::Register
        && store.op1_register() == Register::RAX;

    loads_static_fields && stores_result
}

fn tag_byte_store(instruction: &Instruction) -> Option<Vec<u8>> {
    let is_buffer_store = instruction.mnemonic() == Mnemonic::Mov
        && instruction.op0_kind() == OpKind::Memory
        && instruction.memory_index() != Register::None
        && instruction.memory_displacement64() as i64 == ARRAY_DATA_OFFSET;

    if !is_buffer_store {
        return None;
    }

    match (instruction.op1_kind(), instruction.memory_size()) {
        (OpKind::Immediate8, MemorySize::UInt8) => Some(vec![instruction.immediate8()]),
        (OpKind::Immediate16, MemorySize::UInt16) => Some(instruction.immediate16().to_le_bytes().to_vec()),
        _ => None,
    }
}

fn is_zigzag_shift(instruction: &Instruction) -> bool {
    instruction.mnemonic() == Mnemonic::Sar
        && instruction.op0_kind() == OpKind::Register
        && instruction.op1_kind() == OpKind::Immediate8
        && ZIGZAG_SHIFTS.contains(&u64::from(instruction.immediate8()))
}

fn called_name<'a>(instruction: &Instruction, functions: &'a FunctionTable) -> Option<&'a str> {
    if instruction.mnemonic() != Mnemonic::Call || instruction.op0_kind() != OpKind::NearBranch64 {
        return None;
    }

    let target = u32::try_from(instruction.near_branch_target()).ok()?;
    let index = functions.index_of(target)?;

    Some(&functions.functions[index].name)
}

fn split_tag(tag: u32) -> (u32, u8) {
    (tag >> WIRE_TYPE_BITS, (tag & 0b111) as u8)
}

#[derive(Default)]
struct TagBytes {
    bytes: Vec<u8>,
}

impl TagBytes {
    fn push(&mut self, byte: u8) -> Option<(u32, u8)> {
        self.bytes.push(byte);

        if byte & VARINT_CONTINUATION != 0 {
            return None;
        }

        let tag = decode_varint(&self.bytes);
        self.bytes.clear();

        tag.map(split_tag)
    }
}

fn decode_varint(bytes: &[u8]) -> Option<u32> {
    let mut value: u32 = 0;

    for (position, &byte) in bytes.iter().enumerate() {
        let shift = u32::try_from(position).ok()? * 7;
        value |= u32::from(byte & !VARINT_CONTINUATION).checked_shl(shift)?;
    }

    Some(value)
}

#[derive(Default)]
struct Immediates {
    first_argument: Option<u32>,
    second_argument: Option<u32>,
    third_argument: Option<u32>,
    fourth_argument: Option<u32>,
}

impl Immediates {
    fn track(&mut self, instruction: &Instruction) {
        if instruction.mnemonic() == Mnemonic::Call {
            *self = Self::default();
            return;
        }

        if instruction.op_count() == 0 || instruction.op0_kind() != OpKind::Register {
            return;
        }

        let is_immediate = matches!(
            instruction.op1_kind(),
            OpKind::Immediate8 | OpKind::Immediate32 | OpKind::Immediate8to32 | OpKind::Immediate32to64
        );
        let value = (instruction.mnemonic() == Mnemonic::Mov && is_immediate)
            .then(|| u32::try_from(instruction.immediate(1)).ok())
            .flatten();
        // Tag bytes go in as `mov dl, 0AAh`, a tag as `mov ecx, 5Ah`.
        let slot = match instruction.op0_register() {
            Register::CL | Register::ECX | Register::RCX => &mut self.first_argument,
            Register::DL | Register::EDX | Register::RDX => &mut self.second_argument,
            Register::R8L | Register::R8D | Register::R8 => &mut self.third_argument,
            Register::R9L | Register::R9D | Register::R9 => &mut self.fourth_argument,
            _ => return,
        };
        *slot = value;
    }

    /// `WriteRawTag(output, b1, b2, b3)` takes the tag bytes after the stream.
    fn raw_tag(&self) -> Option<(u32, u8)> {
        let arguments = [self.second_argument, self.third_argument, self.fourth_argument];
        let mut bytes = Vec::new();

        for argument in arguments {
            let byte = u8::try_from(argument?).ok()?;
            bytes.push(byte);

            if byte & VARINT_CONTINUATION == 0 {
                return decode_varint(&bytes).map(split_tag);
            }
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_of_two_bytes_waits_for_the_second() {
        let mut tag = TagBytes::default();

        assert_eq!(tag.push(0xA2), None);
        assert_eq!(tag.push(0x06), Some((100, 2)));
    }

    #[test]
    fn a_tag_names_the_field_and_its_wire_type() {
        assert_eq!(split_tag(0x5A), (11, 2));
        assert_eq!(split_tag(0x0D), (1, 5));
    }

    #[test]
    fn codecs_name_the_encoding_of_their_elements() {
        assert_eq!(encoding_of_codec("SInt32"), WireEncoding::ZigZag);
        assert_eq!(encoding_of_codec("Float"), WireEncoding::Fixed32);
        assert_eq!(encoding_of_codec("Message"), WireEncoding::LengthDelimited);
        assert_eq!(encoding_of_codec("UInt32"), WireEncoding::Varint);
    }
}
