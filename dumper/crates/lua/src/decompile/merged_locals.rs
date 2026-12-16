use std::collections::HashSet;

use crate::instruction::{Instruction, Opcode};
use crate::syntax::{Block, Expression, Statement};

use super::dataflow::{registers_read, registers_written};
use super::expressions::mentions_loop_variable;
use super::{Decompiler, merged_local_name};

pub(super) struct MergedLocals {
    registers: Vec<u8>,
    promoted_here: Vec<u8>,
}

impl Decompiler<'_> {
    pub(super) fn declare_merged_locals(
        &mut self,
        ranges: &[(usize, usize)],
        read_from: &[usize],
        excluded: &[u8],
        is_loop: bool,
        block: &mut Block,
    ) -> MergedLocals {
        let mut registers = self.merged_registers(ranges, read_from);
        registers.retain(|register| !excluded.contains(register));

        let mut promoted_here = Vec::new();

        for &register in &registers {
            if !self.promoted_registers.insert(register) {
                continue;
            }

            promoted_here.push(register);

            let name = merged_local_name(register);
            let value = self.value(usize::from(register));
            let has_no_value = value == Expression::Name(format!("r{register}"));
            let is_stale = is_loop && mentions_loop_variable(&value);
            let initial_values = if has_no_value || is_stale {
                Vec::new()
            } else {
                vec![value]
            };

            block.push(Statement::Local(vec![name.clone()], initial_values));
            self.set_expression(usize::from(register), Expression::Name(name));
        }

        MergedLocals {
            registers,
            promoted_here,
        }
    }

    pub(super) fn end_merged_locals(&mut self, merged: MergedLocals) {
        for &register in &merged.registers {
            self.set_expression(usize::from(register), Expression::Name(merged_local_name(register)));
        }

        for register in merged.promoted_here {
            self.promoted_registers.remove(&register);
        }
    }

    pub(super) fn assign_merged_locals(&mut self, merged: &MergedLocals, block: &mut Block) {
        let leaves_branch = matches!(
            block.last(),
            Some(Statement::Return(_) | Statement::Break | Statement::Continue)
        );
        if leaves_branch {
            return;
        }

        for &register in &merged.registers {
            let name = merged_local_name(register);
            let value = self.value(usize::from(register));

            if value != Expression::Name(name.clone()) {
                block.push(Statement::Assign(vec![Expression::Name(name.clone())], vec![value]));
                self.set_expression(usize::from(register), Expression::Name(name));
            }
        }
    }

    fn merged_registers(&self, ranges: &[(usize, usize)], read_from: &[usize]) -> Vec<u8> {
        let written: HashSet<u8> = ranges
            .iter()
            .flat_map(|&(start, end)| {
                let end = end.min(self.instructions.len());
                &self.instructions[start.min(end)..end]
            })
            .flat_map(registers_written)
            .collect();
        let mut registers: Vec<u8> = written
            .into_iter()
            .filter(|&register| register >= self.function.parameter_count)
            .filter(|&register| read_from.iter().any(|&from| self.is_live_at(register, from)))
            .collect();
        registers.sort_unstable();

        registers
    }

    fn is_live_at(&self, register: u8, from: usize) -> bool {
        for instruction in &self.instructions[from.min(self.instructions.len())..] {
            if registers_read(instruction).contains(&register) {
                return true;
            }

            if registers_written(instruction).contains(&register) || self.loop_binds(instruction, register) {
                return false;
            }
        }

        false
    }

    fn loop_binds(&self, instruction: &Instruction, register: u8) -> bool {
        let base = instruction.a();

        match instruction.opcode {
            Opcode::ForNPrep => (base..=base.saturating_add(2)).contains(&register),
            Opcode::ForGPrep | Opcode::ForGPrepNext | Opcode::ForGPrepInext => {
                let variable_count =
                    self.index_of_pc(instruction.jump_target())
                        .and_then(|index| self.instructions.get(index))
                        .map_or(1, |generic_loop| (generic_loop.aux & 0xff).max(1)) as u8;

                (base..=base.saturating_add(2 + variable_count)).contains(&register)
            }
            _ => false,
        }
    }
}
