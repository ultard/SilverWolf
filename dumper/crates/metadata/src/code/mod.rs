mod compiled;
mod functions;
mod xlua_wrappers;

use iced_x86::{Decoder, DecoderOptions, Instruction, Mnemonic, OpKind};

use pe::Image;

pub use compiled::Code;
pub use functions::FunctionBounds;
pub use xlua_wrappers::{WrapperKind, WrapperName};

pub(crate) use xlua_wrappers::recover_wrapper_names;

pub const MAX_INSTRUCTION_LENGTH: usize = 15;

pub fn instructions<'a>(image: &Image<'a>, rva: u32, max_length: usize) -> impl Iterator<Item = Instruction> + 'a {
    let bytes = image.bytes_in_section(rva, max_length).unwrap_or_default();
    let mut decoder = Decoder::with_ip(64, bytes, u64::from(rva), DecoderOptions::NONE);

    std::iter::from_fn(move || decoder.can_decode().then(|| decoder.decode()))
}

pub fn instructions_at(image: &Image<'_>, rva: u32, count: usize) -> Vec<Instruction> {
    instructions(image, rva, count * MAX_INSTRUCTION_LENGTH)
        .take(count)
        .collect()
}

pub fn near_call_target(instruction: &Instruction) -> Option<u64> {
    let is_direct_call = instruction.mnemonic() == Mnemonic::Call && instruction.op0_kind() == OpKind::NearBranch64;

    is_direct_call.then(|| instruction.near_branch_target())
}

pub fn is_call_to(instruction: &Instruction, target: u64) -> bool {
    near_call_target(instruction) == Some(target)
}

pub fn reaches(instructions: &[Instruction], target: u64) -> bool {
    instructions.iter().any(|instruction| {
        is_call_to(instruction, target)
            || instruction.mnemonic() == Mnemonic::Jmp && instruction.near_branch_target() == target
    })
}

pub fn is_immediate(kind: OpKind) -> bool {
    !matches!(kind, OpKind::Register | OpKind::Memory)
}
