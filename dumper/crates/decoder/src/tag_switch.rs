use iced_x86::{Instruction, Mnemonic, OpKind, Register};

use metadata::code::{is_call_to, is_immediate};
use pe::Image;

const MAX_SWITCH_LENGTH: usize = 24;
const JUMP_TABLE_ENTRY_SIZE: usize = 4;

/// A base class with few subclasses reads the tag in its own reader and branches on it: through a jump table after
/// `cmp eax, last; ja default`, or through a chain of `cmp eax, tag; je case` that may end in `jne default` with the
/// last case falling through. The tag may be offset first, as in `dec eax` before a table that starts at tag 1.
/// Returns each tag with the address of its case.
pub fn switch_cases(image: &Image, instructions: &[Instruction], varint_reader: u64) -> Vec<(u64, u64)> {
    let Some(tag_read) = instructions
        .iter()
        .position(|instruction| is_call_to(instruction, varint_reader))
    else {
        return Vec::new();
    };

    let mut switch = TagSwitch::default();

    for (position, instruction) in instructions
        .iter()
        .enumerate()
        .skip(tag_read + 1)
        .take(MAX_SWITCH_LENGTH)
    {
        if switch.step(image, instruction, &instructions[position + 1..]) {
            break;
        }
    }

    switch.cases
}

#[derive(Default)]
struct TagSwitch {
    offset: i64,
    compared: Option<i64>,
    cases: Vec<(u64, u64)>,
}

impl TagSwitch {
    fn step(&mut self, image: &Image, instruction: &Instruction, following: &[Instruction]) -> bool {
        match instruction.mnemonic() {
            Mnemonic::Dec if holds_tag(instruction, 0) => self.offset += 1,
            Mnemonic::Sub if holds_tag(instruction, 0) && is_immediate(instruction.op1_kind()) => {
                self.offset += immediate(instruction);
            }
            Mnemonic::Add if holds_tag(instruction, 0) && is_immediate(instruction.op1_kind()) => {
                self.offset -= immediate(instruction);
            }
            Mnemonic::Cmp if holds_tag(instruction, 0) && is_immediate(instruction.op1_kind()) => {
                self.compared = Some(immediate(instruction) + self.offset);
            }
            Mnemonic::Test if holds_tag(instruction, 0) && holds_tag(instruction, 1) => {
                self.compared = Some(self.offset);
            }
            Mnemonic::Je => return !self.add_case(instruction.near_branch_target()),
            Mnemonic::Jne => {
                self.add_case(instruction.next_ip());
                return true;
            }
            Mnemonic::Ja => {
                self.add_jump_table(image, following, instruction.near_branch_target());
                return true;
            }
            Mnemonic::Mov if instruction.op0_kind() == OpKind::Memory => {}
            _ => return writes_tag(instruction),
        }

        false
    }

    fn add_case(&mut self, target: u64) -> bool {
        let Some(tag) = self.compared.and_then(|tag| u64::try_from(tag).ok()) else {
            return false;
        };

        self.cases.push((tag, target));

        true
    }

    /// `lea reg, [table]` follows, and each 32-bit entry is the case address relative to the table. A tag no class
    /// uses jumps to the default case.
    fn add_jump_table(&mut self, image: &Image, following: &[Instruction], default_case: u64) {
        let Some(last_entry) = self.compared.map(|compared| compared - self.offset) else {
            return;
        };
        let Some(table) = following
            .iter()
            .take(2)
            .find(|instruction| instruction.mnemonic() == Mnemonic::Lea && instruction.is_ip_rel_memory_operand())
            .map(Instruction::ip_rel_memory_address)
        else {
            return;
        };
        let (Ok(entry_count), Ok(table_rva)) = (usize::try_from(last_entry + 1), u32::try_from(table)) else {
            return;
        };
        let length = entry_count * JUMP_TABLE_ENTRY_SIZE;
        let Some(entries) = image
            .bytes_in_section(table_rva, length)
            .filter(|entries| entries.len() == length)
        else {
            return;
        };

        for (index, entry) in entries.as_chunks::<JUMP_TABLE_ENTRY_SIZE>().0.iter().enumerate() {
            let relative = i32::from_le_bytes(*entry);
            let target = table.wrapping_add_signed(i64::from(relative));
            if target == default_case {
                continue;
            }

            if let Ok(tag) = u64::try_from(index as i64 + self.offset) {
                self.cases.push((tag, target));
            }
        }
    }
}

fn holds_tag(instruction: &Instruction, operand: u32) -> bool {
    instruction.op_kind(operand) == OpKind::Register
        && instruction.op_register(operand).full_register() == Register::RAX
}

fn immediate(instruction: &Instruction) -> i64 {
    i64::from(instruction.immediate(1) as i32)
}

fn writes_tag(instruction: &Instruction) -> bool {
    matches!(instruction.mnemonic(), Mnemonic::Call | Mnemonic::Jmp) || holds_tag(instruction, 0)
}
