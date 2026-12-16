use crate::instruction::{Instruction, Opcode};
use crate::syntax::{Block, Expression, Statement};

use super::dataflow::{is_conditional_jump, registers_read, registers_written};
use super::{Decompiler, merged_local_name, parameter_name};

impl Decompiler<'_> {
    pub(super) fn block(&mut self, start: usize, end: usize) -> Block {
        let mut block = Block::new();
        let mut index = start;

        while index < end {
            index = self.step(index, end, &mut block);
        }

        block
    }

    pub(super) fn step(&mut self, index: usize, end: usize, block: &mut Block) -> usize {
        if let Some(next) = self.try_loop(index, end, block) {
            return next;
        }

        let instruction = self.instructions[index];

        match instruction.opcode {
            Opcode::ForNPrep => self.numeric_for(index, block),
            Opcode::ForGPrep | Opcode::ForGPrepInext | Opcode::ForGPrepNext => self.generic_for(index, block),
            Opcode::Jump | Opcode::JumpX => self.jump(index, end, block),
            Opcode::JumpBack => self.jump_back(index, block),
            Opcode::Return => {
                let values = self.collect_values(instruction.a(), instruction.b());
                block.push(Statement::Return(values));

                self.next_reachable(index + 1, end)
            }
            opcode if is_conditional_jump(opcode) => self
                .try_boolean_select(index)
                .or_else(|| self.try_conditional_value(index, end))
                .unwrap_or_else(|| self.conditional(index, end, block)),
            _ => {
                self.execute(&instruction, block);

                index + 1
            }
        }
    }

    pub(super) fn define(&mut self, register: usize, expression: Expression, block: &mut Block) {
        let name = if self.is_parameter(register) {
            parameter_name(register)
        } else if self.promoted_registers.contains(&(register as u8)) {
            merged_local_name(register as u8)
        } else {
            self.set_expression(register, expression);
            return;
        };

        block.push(Statement::Assign(
            vec![Expression::Name(name.clone())],
            vec![expression],
        ));
        self.set_expression(register, Expression::Name(name));
    }

    pub(super) fn define_loaded_field(
        &mut self,
        register: usize,
        expression: Expression,
        load: &Instruction,
        block: &mut Block,
    ) {
        if self.is_stable(register) || !self.is_overwritten_before_use(register as u8, load) {
            self.define(register, expression, block);
            return;
        }

        let name = self.new_local_name();
        block.push(Statement::Local(vec![name.clone()], vec![expression]));
        self.set_expression(register, Expression::Name(name));
    }

    fn is_overwritten_before_use(&self, register: u8, load: &Instruction) -> bool {
        let from = self.index_of_pc(load.pc).map_or(0, |index| index + 1);
        let mut is_overwritten = false;

        for instruction in &self.instructions[from..] {
            if registers_read(instruction).contains(&register) {
                return is_overwritten;
            }

            if registers_written(instruction).contains(&register) {
                return false;
            }

            is_overwritten = is_overwritten || store_may_overwrite(load, instruction);
        }

        false
    }
}

fn store_may_overwrite(load: &Instruction, store: &Instruction) -> bool {
    match store.opcode {
        Opcode::SetTable | Opcode::SetList => true,
        Opcode::SetTableN => match load.opcode {
            Opcode::GetTableN => load.c() == store.c(),
            Opcode::GetTable => true,
            _ => false,
        },
        Opcode::SetTableKS => match load.opcode {
            Opcode::GetTableKS => load.aux == store.aux,
            Opcode::GetTable => true,
            _ => false,
        },
        _ => false,
    }
}
