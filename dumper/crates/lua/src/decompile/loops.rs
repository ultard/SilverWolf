use crate::instruction::Opcode;
use crate::syntax::{BinaryOperator, Block, Expression, Statement};

use super::Decompiler;
use super::dataflow::is_conditional_jump;
use super::expressions::{iterator_list, negate};

impl Decompiler<'_> {
    pub(super) fn try_loop(&mut self, index: usize, end: usize, block: &mut Block) -> Option<usize> {
        let back_jump_index = *self.loop_end_by_header.get(&index)?;
        if back_jump_index >= end {
            return None;
        }

        let back_jump = self.instructions[back_jump_index];
        let after = back_jump_index + 1;
        let after_pc = self.pc_at(after);
        let header_pc = self.pc_at(index);

        if is_conditional_jump(back_jump.opcode) {
            self.declare_tables_used_in(index, back_jump_index, block);
            let merged = self.declare_merged_locals(&[(index, back_jump_index)], &[index, after], &[], true, block);
            let mut body = self.loop_body(index, back_jump_index, after_pc, header_pc);
            let until = negate(self.enter_condition(&back_jump));
            self.assign_merged_locals(&merged, &mut body);
            self.end_merged_locals(merged);
            block.push(Statement::Repeat(body, until));

            return Some(after);
        }

        let condition_jumps: Vec<usize> = (index..back_jump_index)
            .take_while(|&position| self.exits_loop(position, after))
            .collect();
        let body_start = index + condition_jumps.len();

        self.declare_tables_used_in(body_start, back_jump_index, block);
        let merged = self.declare_merged_locals(&[(body_start, back_jump_index)], &[index, after], &[], true, block);
        let condition = condition_jumps
            .iter()
            .map(|&position| self.enter_condition(&self.instructions[position]))
            .reduce(|left, right| Expression::binary(BinaryOperator::And, left, right))
            .unwrap_or(Expression::Boolean(true));
        let mut body = self.loop_body(body_start, back_jump_index, after_pc, header_pc);
        self.assign_merged_locals(&merged, &mut body);
        self.end_merged_locals(merged);
        block.push(Statement::While(condition, body));

        Some(after)
    }

    fn exits_loop(&self, position: usize, after: usize) -> bool {
        let instruction = self.instructions[position];

        is_conditional_jump(instruction.opcode)
            && self
                .index_of_pc(instruction.jump_target())
                .is_none_or(|target| target >= after)
    }

    pub(super) fn numeric_for(&mut self, index: usize, block: &mut Block) -> usize {
        let prepare = self.instructions[index];
        let base = usize::from(prepare.a());
        let limit = self.value(base);
        let step = self.value(base + 1);
        let start = self.value(base + 2);

        let Some(body_start_pc) = self.instructions.get(index + 1).map(|instruction| instruction.pc) else {
            return self.unstructured_loop(index, "[for-num: unstructured]", block);
        };

        let target_pc = prepare.jump_target();
        let scan_end = self
            .index_of_pc(target_pc)
            .filter(|&target| target > index)
            .unwrap_or(self.instructions.len());
        let loop_index = (index + 1..scan_end).find(|&position| {
            let instruction = self.instructions[position];

            instruction.opcode == Opcode::ForNLoop && instruction.jump_target() == body_start_pc
        });
        let Some(loop_index) = loop_index else {
            return self.unstructured_loop(index, "[for-num: unstructured]", block);
        };

        let variable = format!("i{}", base + 2);
        self.set_expression(base + 2, Expression::Name(variable.clone()));

        let body_start = index + 1;
        let after = loop_index + 1;
        let control_registers = [base as u8, (base + 1) as u8, (base + 2) as u8];

        self.declare_tables_used_in(body_start, loop_index, block);
        let merged = self.declare_merged_locals(
            &[(body_start, loop_index)],
            &[body_start, after],
            &control_registers,
            true,
            block,
        );
        let saved_registers = self.registers.clone();
        let continue_pc = self.pc_at(loop_index);
        let mut body = self.loop_body(body_start, loop_index, target_pc, continue_pc);
        self.assign_merged_locals(&merged, &mut body);
        self.registers = saved_registers;
        self.end_merged_locals(merged);

        let step = if step == Expression::Number(1.0) {
            None
        } else {
            Some(step)
        };
        block.push(Statement::NumericFor {
            variable,
            start,
            stop: limit,
            step,
            body,
        });

        after
    }

    pub(super) fn generic_for(&mut self, index: usize, block: &mut Block) -> usize {
        let prepare = self.instructions[index];
        let base = usize::from(prepare.a());
        let generator = self.value(base);
        let state = self.value(base + 1);
        let control = self.value(base + 2);
        let target_pc = prepare.jump_target();

        let Some(loop_index) = self.index_of_pc(target_pc).filter(|&target| target > index) else {
            return self.unstructured_loop(index, "[for-in: unstructured]", block);
        };

        let variable_count = (self.instructions[loop_index].aux & 0xff).max(1) as usize;
        let variables: Vec<String> = (0..variable_count)
            .map(|offset| format!("k{}", base + 3 + offset))
            .collect();

        for (offset, variable) in variables.iter().enumerate() {
            self.set_expression(base + 3 + offset, Expression::Name(variable.clone()));
        }

        let iterators = iterator_list(generator, state, control);
        let after = loop_index + 1;
        let bound_registers: Vec<u8> = (base..=base + 2 + variable_count)
            .map(|register| register as u8)
            .collect();

        self.declare_tables_used_in(index + 1, loop_index, block);
        let merged = self.declare_merged_locals(
            &[(index + 1, loop_index)],
            &[index + 1, after],
            &bound_registers,
            true,
            block,
        );
        let exit_pc = self
            .instructions
            .get(after)
            .map_or(target_pc, |instruction| instruction.pc);
        let saved_registers = self.registers.clone();
        let mut body = self.loop_body(index + 1, loop_index, exit_pc, target_pc);
        self.assign_merged_locals(&merged, &mut body);
        self.registers = saved_registers;
        self.end_merged_locals(merged);
        block.push(Statement::GenericFor {
            variables,
            iterators,
            body,
        });

        after
    }

    fn loop_body(&mut self, start: usize, end: usize, exit_pc: usize, continue_pc: usize) -> Block {
        self.loop_exit_pcs.push(exit_pc);
        self.loop_continue_pcs.push(continue_pc);
        self.merge_pcs.push(None);

        let body = self.block(start, end);

        self.merge_pcs.pop();
        self.loop_continue_pcs.pop();
        self.loop_exit_pcs.pop();

        body
    }

    fn unstructured_loop(&mut self, index: usize, comment: &str, block: &mut Block) -> usize {
        self.is_partial = true;
        block.push(Statement::Comment(comment.to_owned()));

        index + 1
    }
}
