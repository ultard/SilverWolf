use crate::instruction::Opcode;
use crate::syntax::Block;
use crate::syntax::Expression;

use super::Decompiler;
use super::dataflow::{is_conditional_jump, is_pure_value, registers_written};
use super::expressions::{conditional_value, contains, has_call, negate};

const MAX_VALUE_DEPTH: u32 = 96;

impl Decompiler<'_> {
    pub(super) fn try_conditional_value(&mut self, index: usize, end: usize) -> Option<usize> {
        let region_end = self.value_region_end(index, end)?;
        let register = (index..region_end)
            .rev()
            .find_map(|position| registers_written(&self.instructions[position]).first().copied())?;

        if !self.writes_only(register, index, region_end) {
            return None;
        }

        let saved_registers = self.registers.clone();
        let previous = self.value(usize::from(register));
        let saved_promoted = std::mem::take(&mut self.promoted_registers);
        let value = self.rebuild_value(index, region_end, register, 0);
        self.promoted_registers = saved_promoted;
        self.registers = saved_registers;
        let value = value?;

        if has_call(&previous) && contains(&value, &previous) {
            return None;
        }

        if has_call(&value) && self.read_count(register, region_end) > 1 {
            return None;
        }

        self.set_expression(usize::from(register), value);

        Some(region_end)
    }

    fn value_region_end(&self, index: usize, end: usize) -> Option<usize> {
        let start = self.instructions[index];
        if !is_conditional_jump(start.opcode) {
            return None;
        }

        let mut region_end = self.index_of_pc(start.jump_target())?;
        if region_end <= index || region_end > end {
            return None;
        }

        'widen: loop {
            for instruction in &self.instructions[index..region_end] {
                if !is_pure_value(instruction.opcode) {
                    return None;
                }

                if !is_conditional_jump(instruction.opcode) && instruction.opcode != Opcode::Jump {
                    continue;
                }

                let target = self.index_of_pc(instruction.jump_target())?;
                if target <= index || target > end {
                    return None;
                }

                if target > region_end {
                    region_end = target;
                    continue 'widen;
                }
            }

            return Some(region_end);
        }
    }

    fn writes_only(&self, register: u8, start: usize, end: usize) -> bool {
        self.instructions[start..end]
            .iter()
            .flat_map(registers_written)
            .all(|written| {
                written == register
                    || (self.read_count(written, end) == 0 && !self.promoted_registers.contains(&written))
            })
    }

    fn rebuild_value(&mut self, start: usize, end: usize, register: u8, depth: u32) -> Option<Expression> {
        if depth > MAX_VALUE_DEPTH || start > end {
            return None;
        }

        let branch = (start..end).find(|&position| {
            let instruction = self.instructions[position];

            is_conditional_jump(instruction.opcode)
                || instruction.opcode == Opcode::Jump
                || (instruction.opcode == Opcode::LoadB && instruction.c() != 0)
        });

        let Some(branch) = branch else {
            self.execute_values(start, end);
            return Some(self.value(usize::from(register)));
        };

        self.execute_values(start, branch);
        let instruction = self.instructions[branch];

        if instruction.opcode == Opcode::Jump {
            let target = self.forward_target(branch, instruction.jump_target(), end)?;
            return self.rebuild_value(target, end, register, depth + 1);
        }

        if instruction.opcode == Opcode::LoadB {
            self.execute(&instruction, &mut Block::new());
            let target = self.forward_target(branch, instruction.skip_target(), end)?;

            return self.rebuild_value(target, end, register, depth + 1);
        }

        let target = self.forward_target(branch, instruction.jump_target(), end)?;
        let jump_condition = negate(self.enter_condition(&instruction));
        let saved_registers = self.registers.clone();
        let when_jumping = self.rebuild_value(target, end, register, depth + 1)?;
        self.registers = saved_registers.clone();
        let when_falling_through = self.rebuild_value(branch + 1, end, register, depth + 1)?;
        self.registers = saved_registers;

        Some(conditional_value(jump_condition, when_jumping, when_falling_through))
    }

    fn forward_target(&self, from: usize, pc: usize, end: usize) -> Option<usize> {
        self.index_of_pc(pc).filter(|&target| target > from && target <= end)
    }

    pub(super) fn execute_values(&mut self, start: usize, end: usize) {
        let mut ignored = Block::new();

        for position in start..end {
            let instruction = self.instructions[position];

            if !is_conditional_jump(instruction.opcode) && instruction.opcode != Opcode::Jump {
                self.execute(&instruction, &mut ignored);
            }
        }
    }
}
