use iced_x86::{Instruction, Mnemonic};
use rayon::prelude::*;

use pe::Image;

use super::{FunctionBounds, is_call_to};
use crate::Metadata;

const CALL_OPCODE: u8 = 0xE8;
const CALL_LENGTH: usize = 5;

/// The compiled functions of `GameAssembly.dll`. A function ends where the next one starts, because il2cpp lays
/// methods out back to back, often with no `int3` padding between them.
pub struct Code<'a> {
    image: Image<'a>,
    functions: FunctionBounds,
}

impl<'a> Code<'a> {
    pub fn new(metadata: &'a Metadata) -> Self {
        Self {
            image: metadata.game_assembly(),
            functions: FunctionBounds::new(metadata),
        }
    }

    pub fn image(&self) -> &Image<'a> {
        &self.image
    }

    pub fn instructions(&self, rva: u64) -> Vec<Instruction> {
        self.functions
            .instructions(&self.image, rva)
            .take_while(|instruction| instruction.mnemonic() != Mnemonic::Int3 && !instruction.is_invalid())
            .collect()
    }

    pub fn is_start(&self, rva: u64) -> bool {
        self.functions.starts().binary_search(&rva).is_ok()
    }

    pub fn containing(&self, rva: u64) -> Option<u64> {
        let starts = self.functions.starts();
        let next = starts.partition_point(|&start| start <= rva);

        next.checked_sub(1).map(|position| starts[position])
    }

    pub fn callers(&self, target: u64) -> Vec<u64> {
        let mut callers: Vec<u64> = self
            .image
            .sections()
            .iter()
            .filter(|section| section.is_executable())
            .flat_map(|section| {
                call_sites(
                    u64::from(section.virtual_address),
                    self.image.section_bytes(section),
                    target,
                )
            })
            .filter_map(|call| self.containing(call))
            .collect();

        callers.sort_unstable();
        callers.dedup();

        callers
            .into_par_iter()
            .filter(|&caller| {
                self.instructions(caller)
                    .iter()
                    .any(|instruction| is_call_to(instruction, target))
            })
            .collect()
    }
}

fn call_sites(start: u64, code: &[u8], target: u64) -> Vec<u64> {
    (0..code.len().saturating_sub(CALL_LENGTH))
        .into_par_iter()
        .filter(|&offset| code[offset] == CALL_OPCODE)
        .filter_map(|offset| {
            let displacement = i32::from_le_bytes(code[offset + 1..offset + CALL_LENGTH].try_into().ok()?);
            let call = start + offset as u64;
            let next = call + CALL_LENGTH as u64;

            (next.checked_add_signed(i64::from(displacement)) == Some(target)).then_some(call)
        })
        .collect()
}
