use std::collections::{HashMap, HashSet};

use iced_x86::{Instruction, InstructionInfoFactory, Mnemonic, OpAccess, OpKind, Register};

use metadata::code::{is_call_to, is_immediate};

pub struct PresenceBits {
    pub tested_count: usize,
    pub word_count: usize,
}

pub fn presence_bits(instructions: &[Instruction], varint_reader: u64) -> PresenceBits {
    let mut info_factory = InstructionInfoFactory::new();
    let mut word_by_register: HashMap<Register, usize> = HashMap::new();
    let mut constant_by_register: HashMap<Register, u64> = HashMap::new();
    let mut tested_bits: HashSet<(usize, u32)> = HashSet::new();
    let mut words_before_first_test = 0;

    for (position, instruction) in instructions.iter().enumerate() {
        let next = instructions.get(position + 1);
        if let Some((register, bit)) = tested_bit(instruction, next, &constant_by_register)
            && let Some(&word) = word_by_register.get(&register)
        {
            tested_bits.insert((word, bit));
        }

        if tested_bits.is_empty() && is_call_to(instruction, varint_reader) {
            words_before_first_test += 1;
        }

        if instruction.mnemonic() == Mnemonic::Pop {
            continue;
        }

        let copied_word = copied_register(instruction).and_then(|source| word_by_register.get(&source).copied());
        for written in written_registers(&mut info_factory, instruction) {
            word_by_register.remove(&written);
            constant_by_register.remove(&written);
        }

        if is_call_to(instruction, varint_reader) {
            word_by_register.insert(Register::RAX, position);
        }

        if let Some(word) = copied_word {
            word_by_register.insert(instruction.op0_register().full_register(), word);
        }

        if let Some((register, constant)) = loaded_constant(instruction) {
            constant_by_register.insert(register, constant);
        }
    }

    PresenceBits {
        tested_count: tested_bits.len(),
        word_count: words_before_first_test,
    }
}

fn tested_bit(
    instruction: &Instruction,
    next: Option<&Instruction>,
    constant_by_register: &HashMap<Register, u64>,
) -> Option<(Register, u32)> {
    if instruction.op0_kind() != OpKind::Register {
        return None;
    }

    let register = instruction.op0_register();
    let mask = match (instruction.mnemonic(), instruction.op1_kind()) {
        (Mnemonic::Bt, kind) if is_immediate(kind) => 1u64.checked_shl(instruction.immediate(1) as u32)?,
        (Mnemonic::Test, kind) if is_immediate(kind) => instruction.immediate(1),
        (Mnemonic::Test, OpKind::Register) if instruction.op1_register() == register => sign_bit(register, next)?,
        (Mnemonic::Test, OpKind::Register) => *constant_by_register.get(&instruction.op1_register().full_register())?,
        _ => return None,
    };

    mask.is_power_of_two()
        .then(|| (register.full_register(), mask.trailing_zeros()))
}

fn sign_bit(register: Register, next: Option<&Instruction>) -> Option<u64> {
    let branches_on_sign = next.is_some_and(|next| matches!(next.mnemonic(), Mnemonic::Js | Mnemonic::Jns));
    let bit_count = u32::try_from(register.size()).ok()? * 8;

    branches_on_sign.then(|| 1u64 << (bit_count - 1))
}

fn copied_register(instruction: &Instruction) -> Option<Register> {
    let is_copy = instruction.mnemonic() == Mnemonic::Mov
        && instruction.op0_kind() == OpKind::Register
        && instruction.op1_kind() == OpKind::Register;

    is_copy.then(|| instruction.op1_register().full_register())
}

fn loaded_constant(instruction: &Instruction) -> Option<(Register, u64)> {
    let loads_constant = instruction.mnemonic() == Mnemonic::Mov
        && instruction.op0_kind() == OpKind::Register
        && is_immediate(instruction.op1_kind());

    loads_constant.then(|| (instruction.op0_register().full_register(), instruction.immediate(1)))
}

pub fn written_registers(info_factory: &mut InstructionInfoFactory, instruction: &Instruction) -> Vec<Register> {
    info_factory
        .info(instruction)
        .used_registers()
        .iter()
        .filter(|used| {
            matches!(
                used.access(),
                OpAccess::Write | OpAccess::ReadWrite | OpAccess::CondWrite
            )
        })
        .map(|used| used.register().full_register())
        .collect()
}
