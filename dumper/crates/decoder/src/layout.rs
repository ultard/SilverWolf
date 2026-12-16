use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

use anyhow::{Context, Result, bail};
use iced_x86::{Instruction, InstructionInfoFactory, Mnemonic, OpKind, Register};
use metadata::model::{Field, FieldAttributes, TypeId};

use metadata::code::{is_immediate, reaches};

use crate::presence_bits::{presence_bits, written_registers};
use crate::program::Program;
use crate::readers::RowReaders;
use crate::shape::{Shape, shape};

const PRESENCE_BITS_PER_WORD: usize = 64;
const FIELD_ACCESS_MASK: u16 = 0x07;
/// Field offsets of a class start after the object header, and the metadata gives a struct's fields as if boxed.
const OBJECT_HEADER_SIZE: u32 = 0x10;
const VOLATILE_REGISTERS: [Register; 7] = [
    Register::RAX,
    Register::RCX,
    Register::RDX,
    Register::R8,
    Register::R9,
    Register::R10,
    Register::R11,
];

pub struct RowLayout {
    pub has_presence_bits: bool,
    pub presence_word_count: usize,
    pub fields: Vec<LayoutField>,
}

pub struct LayoutField {
    pub name: String,
    pub shape: Shape,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Held {
    ResultSlot,
    Row,
    CallResult(u64),
}

/// The source order of fields is shuffled by the obfuscator, so the order comes from the reader: the first access to
/// each field offset through the row object. A struct without a reader of its own is read inline by its owner, field
/// by field in declaration order. `body` is the function that reads a class after its subclass tag.
pub fn row_layout(program: &Program, readers: &RowReaders, type_id: TypeId, body: Option<u64>) -> Result<RowLayout> {
    let definition = program.metadata.type_definition(type_id);
    let is_value_type = definition.is_value_type;
    let instance_fields = instance_fields(program, type_id);

    let access = match body.filter(|_| !is_value_type) {
        Some(body) => Some(body_access(program, readers, body)),
        None => readers
            .rva(type_id)
            .map(|reader| reader_access(program, readers, reader, is_value_type)),
    };
    let order = match &access {
        Some(access) => read_order(access, is_value_type, &instance_fields)
            .with_context(|| format!("the reader of {}", program.metadata.full_name(type_id)))?,
        None if is_value_type => (0..instance_fields.len()).collect(),
        None => bail!("{} has no reader", program.metadata.full_name(type_id)),
    };
    let reads_presence_word = access.as_ref().is_some_and(|access| access.reads_varint);
    let words_read = access.as_ref().map_or(0, |access| access.presence_words);

    let fields: Vec<LayoutField> = order
        .into_iter()
        .map(|position| {
            let field = instance_fields[position];

            LayoutField {
                name: field.name.clone(),
                shape: shape(program.metadata, field.type_ref),
            }
        })
        .collect();

    Ok(RowLayout {
        has_presence_bits: !is_value_type && reads_presence_word,
        presence_word_count: fields.len().max(1).div_ceil(PRESENCE_BITS_PER_WORD).max(words_read),
        fields,
    })
}

fn instance_fields<'a>(program: &Program<'a>, type_id: TypeId) -> Vec<&'a Field> {
    let mut hierarchy = vec![type_id];
    while let Some(parent) = program
        .metadata
        .base_class(*hierarchy.last().expect("starts with the type itself"))
    {
        hierarchy.push(parent);
    }

    hierarchy
        .iter()
        .rev()
        .flat_map(|&class| &program.metadata.type_definition(class).fields)
        .filter(|field| !field.attributes.is_static() && !field.attributes.is_literal())
        .collect()
}

fn read_order(access: &ReaderAccess, is_value_type: bool, instance_fields: &[&Field]) -> Result<Vec<usize>> {
    let field_by_offset: HashMap<u32, usize> = instance_fields
        .iter()
        .enumerate()
        .map(|(position, field)| (field.offset, position))
        .collect();

    let mut order = Vec::with_capacity(instance_fields.len());
    let mut is_read = vec![false; instance_fields.len()];
    for offset in &access.offsets {
        let Some(&position) = field_by_offset.get(offset) else {
            continue;
        };

        if !is_read[position] {
            is_read[position] = true;
            order.push(position);
        }
    }

    if !is_value_type {
        if access.presence_tests != order.len() {
            bail!(
                "tests {} presence bits but reads {} fields",
                access.presence_tests,
                order.len()
            );
        }

        return Ok(order);
    }

    let unread: Vec<&str> = instance_fields
        .iter()
        .zip(&is_read)
        .filter(|(field, is_read)| !**is_read && field.attributes.0 & FIELD_ACCESS_MASK == FieldAttributes::PUBLIC)
        .map(|(field, _)| field.name.as_str())
        .collect();

    if !unread.is_empty() {
        bail!("never touches {}", unread.join(", "));
    }

    Ok(order)
}

struct ReaderAccess {
    offsets: Vec<u32>,
    presence_tests: usize,
    presence_words: usize,
    reads_varint: bool,
}

struct ReaderScan {
    offsets: Vec<u32>,
    row_tail_call: Option<u64>,
}

/// Many class readers allocate the row, write its field initializers and tail-call a second reader that takes the
/// row itself in `rdx`. That second reader reads the fields, so it is followed. A later tail call reads a subclass
/// instance the result slot already held, so only the first counts.
fn reader_access(program: &Program, readers: &RowReaders, reader: u64, is_value_type: bool) -> ReaderAccess {
    let varint_reader = readers.varint_reader();
    let instructions = program.code.instructions(reader);
    let scan = scan_reader(&instructions, Held::ResultSlot, is_value_type);
    let bits = presence_bits(&instructions, varint_reader);
    let mut access = ReaderAccess {
        offsets: scan.offsets,
        presence_tests: bits.tested_count,
        presence_words: bits.word_count,
        reads_varint: reaches(&instructions, varint_reader),
    };

    let Some(body) = scan.row_tail_call.filter(|_| !is_value_type) else {
        return access;
    };

    let body = program.code.instructions(body);
    access
        .offsets
        .extend(scan_reader(&body, Held::Row, is_value_type).offsets);
    let body_bits = presence_bits(&body, varint_reader);
    access.presence_tests += body_bits.tested_count;
    access.presence_words = access.presence_words.max(body_bits.word_count);
    access.reads_varint |= reaches(&body, varint_reader);

    access
}

fn body_access(program: &Program, readers: &RowReaders, body: u64) -> ReaderAccess {
    let varint_reader = readers.varint_reader();
    if body == varint_reader {
        return ReaderAccess {
            offsets: Vec::new(),
            presence_tests: 0,
            presence_words: 1,
            reads_varint: true,
        };
    }

    let instructions = program.code.instructions(body);
    let bits = presence_bits(&instructions, varint_reader);

    ReaderAccess {
        offsets: scan_reader(&instructions, Held::Row, false).offsets,
        presence_tests: bits.tested_count,
        presence_words: bits.word_count,
        reads_varint: reaches(&instructions, varint_reader),
    }
}

fn scan_reader(instructions: &[Instruction], held_in_rdx: Held, is_value_type: bool) -> ReaderScan {
    let mut held = HashMap::from([(Register::RDX, held_in_rdx)]);
    let row_marker = if is_value_type { Held::ResultSlot } else { Held::Row };
    let offset_correction = if is_value_type { OBJECT_HEADER_SIZE } else { 0 };
    let function_range = function_range(instructions);
    let mut info_factory = InstructionInfoFactory::new();
    let mut offsets = Vec::new();
    let mut row_tail_call = None;

    for instruction in instructions {
        if let Some(displacement) = row_access(instruction, &held, row_marker) {
            offsets.push(displacement + offset_correction);
        }

        let is_row_tail_call = instruction.mnemonic() == Mnemonic::Jmp
            && instruction.op0_kind() == OpKind::NearBranch64
            && !function_range.contains(&instruction.near_branch_target())
            && held.get(&Register::RDX) == Some(&Held::Row);
        if is_row_tail_call && row_tail_call.is_none() {
            row_tail_call = Some(instruction.near_branch_target());
        }

        let stored_row = stored_into_result_slot(instruction, &held);
        let written: HashSet<Register> = written_registers(&mut info_factory, instruction).into_iter().collect();
        let carried = carried_value(instruction, &held);

        if instruction.mnemonic() == Mnemonic::Call {
            VOLATILE_REGISTERS.iter().for_each(|register| _ = held.remove(register));
        }

        if instruction.mnemonic() != Mnemonic::Pop {
            written.iter().for_each(|register| _ = held.remove(register));
        }

        if let Some(value) = carried {
            held.insert(instruction.op0_register().full_register(), value);
        }

        if instruction.mnemonic() == Mnemonic::Call {
            held.insert(Register::RAX, Held::CallResult(instruction.ip()));
        }

        if let Some(register) = stored_row {
            mark_row(&mut held, register);
        }
    }

    ReaderScan { offsets, row_tail_call }
}

fn mark_row(held: &mut HashMap<Register, Held>, stored: Register) {
    let stored_value = held.get(&stored).copied();
    held.insert(stored, Held::Row);

    let Some(Held::CallResult(call)) = stored_value else {
        return;
    };

    for value in held.values_mut() {
        if *value == Held::CallResult(call) {
            *value = Held::Row;
        }
    }
}

fn function_range(instructions: &[Instruction]) -> Range<u64> {
    let start = instructions.first().map_or(0, Instruction::ip);
    let end = instructions.last().map_or(0, Instruction::next_ip);

    start..end
}

fn stored_into_result_slot(instruction: &Instruction, held: &HashMap<Register, Held>) -> Option<Register> {
    let stores_register = instruction.mnemonic() == Mnemonic::Mov
        && instruction.op0_kind() == OpKind::Memory
        && instruction.op1_kind() == OpKind::Register
        && instruction.memory_index() == Register::None
        && instruction.memory_displacement64() == 0
        && held.get(&instruction.memory_base()) == Some(&Held::ResultSlot);

    stores_register.then(|| instruction.op1_register().full_register())
}

/// The displacement of a memory operand or of an `add`/`sub`/`lea` based on the row. Offset 0x80 does not fit a signed
/// byte, so compilers write `add reg, 80h` as `sub reg, -80h`.
fn row_access(instruction: &Instruction, held: &HashMap<Register, Held>, row_marker: Held) -> Option<u32> {
    let is_row = |register: Register| held.get(&register.full_register()) == Some(&row_marker);

    let adds_immediate_to_row = matches!(instruction.mnemonic(), Mnemonic::Add | Mnemonic::Sub)
        && instruction.op0_kind() == OpKind::Register
        && is_immediate(instruction.op1_kind())
        && is_row(instruction.op0_register());
    if adds_immediate_to_row {
        return added_offset(instruction);
    }

    let has_row_memory_operand = (0..instruction.op_count())
        .any(|operand| instruction.op_kind(operand) == OpKind::Memory)
        && instruction.memory_index() == Register::None
        && is_row(instruction.memory_base());
    if !has_row_memory_operand {
        return None;
    }

    u32::try_from(instruction.memory_displacement64()).ok()
}

fn added_offset(instruction: &Instruction) -> Option<u32> {
    let immediate = instruction.immediate(1) as i64;
    let offset = match instruction.mnemonic() {
        Mnemonic::Sub => immediate.checked_neg()?,
        _ => immediate,
    };

    u32::try_from(offset).ok()
}

fn carried_value(instruction: &Instruction, held: &HashMap<Register, Held>) -> Option<Held> {
    if instruction.mnemonic() != Mnemonic::Mov
        || instruction.op0_kind() != OpKind::Register
        || instruction.op0_register().size() != 8
    {
        return None;
    }

    match instruction.op1_kind() {
        OpKind::Register => held.get(&instruction.op1_register()).copied(),
        OpKind::Memory => {
            let loads_row = instruction.memory_index() == Register::None
                && instruction.memory_displacement64() == 0
                && held.get(&instruction.memory_base()) == Some(&Held::ResultSlot);

            loads_row.then_some(Held::Row)
        }
        _ => None,
    }
}
