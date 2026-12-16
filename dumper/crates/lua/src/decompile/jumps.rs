use crate::instruction::{Instruction, Opcode};
use crate::syntax::{Block, Statement};

use super::Decompiler;
use super::dataflow::is_conditional_jump;
use super::expressions::negate;

impl Decompiler<'_> {
    pub(super) fn jump(&mut self, index: usize, end: usize, block: &mut Block) -> usize {
        let target_pc = self.instructions[index].branch_target();

        if self.loop_exit_pcs.last() == Some(&target_pc) {
            block.push(Statement::Break);
            return index + 1;
        }

        if self.loop_continue_pcs.last() == Some(&target_pc) {
            block.push(Statement::Continue);
            return index + 1;
        }

        let Some(target) = self.index_of_pc(target_pc) else {
            return index + 1;
        };

        if target > index + 1 {
            let skipped_end = target.min(end);

            if !self.has_jump_into(Some(index), index + 1, skipped_end) {
                return skipped_end;
            }
        }

        if target >= end || target == index + 1 {
            return index + 1;
        }

        let kind = if target <= index { "goto" } else { "jump" };
        self.is_partial = true;
        block.push(Statement::Comment(format!("[{kind} ->{target_pc}]")));

        index + 1
    }

    pub(super) fn jump_back(&mut self, index: usize, block: &mut Block) -> usize {
        let target_pc = self.instructions[index].jump_target();

        if self.loop_exit_pcs.last() == Some(&target_pc) {
            block.push(Statement::Continue);
        }

        index + 1
    }

    fn jump_destination(&self, instruction: &Instruction) -> Option<usize> {
        let pc = match instruction.opcode {
            Opcode::Jump
            | Opcode::JumpBack
            | Opcode::ForNPrep
            | Opcode::ForNLoop
            | Opcode::ForGPrep
            | Opcode::ForGLoop
            | Opcode::ForGPrepInext
            | Opcode::ForGPrepNext
            | Opcode::DepJumpIfEqK
            | Opcode::DepJumpIfNotEqK => instruction.jump_target(),
            Opcode::JumpX => instruction.long_jump_target(),
            Opcode::FastCall | Opcode::FastCall1 | Opcode::FastCall2 | Opcode::FastCall2K => instruction.skip_target(),
            Opcode::LoadB if instruction.c() != 0 => instruction.skip_target(),
            opcode if is_conditional_jump(opcode) => instruction.jump_target(),
            _ => return None,
        };

        self.index_of_pc(pc)
    }

    pub(super) fn next_reachable(&self, from: usize, end: usize) -> usize {
        (from..end)
            .find(|&index| self.has_jump_into(None, index, index + 1))
            .unwrap_or(end)
    }

    fn has_jump_into(&self, excluded: Option<usize>, start: usize, end: usize) -> bool {
        self.instructions.iter().enumerate().any(|(index, instruction)| {
            let is_counted = Some(index) != excluded && !self.consumed_guard_jumps.contains(&index);

            is_counted
                && self
                    .jump_destination(instruction)
                    .is_some_and(|destination| destination >= start && destination < end)
        })
    }

    pub(super) fn try_boolean_select(&mut self, index: usize) -> Option<usize> {
        let jump = self.instructions[index];
        if !is_conditional_jump(jump.opcode) {
            return None;
        }

        let skip = *self.instructions.get(index + 1)?;
        if skip.opcode != Opcode::LoadB || skip.c() == 0 {
            return None;
        }

        let target = self.index_of_pc(jump.jump_target())?;
        if target != index + 2 {
            return None;
        }

        let set = *self.instructions.get(target)?;
        if set.opcode != Opcode::LoadB || set.a() != skip.a() {
            return None;
        }

        let enter = self.enter_condition(&jump);
        let value = if set.b() != 0 { negate(enter) } else { enter };
        self.set_expression(usize::from(skip.a()), value);

        Some(target + 1)
    }
}
