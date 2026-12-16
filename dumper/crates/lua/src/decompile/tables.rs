use crate::instruction::{Instruction, Opcode};
use crate::syntax::{Block, Expression, Statement, TableItem};

use super::dataflow::{is_false_reset, registers_read, registers_written, uses_only_as_store_target};
use super::{Decompiler, RegisterValue};

impl Decompiler<'_> {
    pub(super) fn new_table(&mut self, instruction: &Instruction, block: &mut Block) {
        let register = usize::from(instruction.a());
        self.set_table(register, Vec::new());

        let Some(index) = self.index_of_pc(instruction.pc) else {
            return;
        };

        if self.table_value_read_count(instruction.a(), index + 1) >= 2 {
            self.declare_table(register, block);
        }
    }

    pub(super) fn set_list(&mut self, instruction: &Instruction, block: &mut Block) {
        let register = usize::from(instruction.a());
        let values = self.collect_values(instruction.b(), instruction.c());

        if let Some(Some(RegisterValue::Table(items))) = self.registers.get_mut(register) {
            items.extend(values.into_iter().map(TableItem::Positional));
            return;
        }

        let first_index = instruction.aux as usize;

        for (offset, value) in values.into_iter().enumerate() {
            let target = Expression::index(self.value(register), Expression::Number((first_index + offset) as f64));
            block.push(Statement::Assign(vec![target], vec![value]));
        }
    }

    pub(super) fn store_item(
        &mut self,
        table: usize,
        target: Expression,
        value: Expression,
        item: TableItem,
        block: &mut Block,
    ) {
        if let Some(Some(RegisterValue::Table(items))) = self.registers.get_mut(table) {
            items.push(item);
            return;
        }

        block.push(Statement::Assign(vec![target], vec![value]));
    }

    pub(super) fn declare_table(&mut self, register: usize, block: &mut Block) {
        let Some(Some(RegisterValue::Table(items))) = self.registers.get(register) else {
            return;
        };

        let constructor = Expression::Table(items.clone());
        let name = self.new_local_name();
        block.push(Statement::Local(vec![name.clone()], vec![constructor]));
        self.set_expression(register, Expression::Name(name));
    }

    pub(super) fn declare_tables_used_in(&mut self, start: usize, end: usize, block: &mut Block) {
        let end = end.min(self.instructions.len());
        let mut registers: Vec<usize> = Vec::new();

        for instruction in &self.instructions[start.min(end)..end] {
            let Some(register) = stored_table(instruction) else {
                continue;
            };

            if self.holds_table(register) && !registers.contains(&register) {
                registers.push(register);
            }
        }

        for register in 0..self.registers.len() {
            let is_read = self.holds_table(register)
                && !registers.contains(&register)
                && self.is_table_read_as_value(register as u8, start, end);

            if is_read {
                registers.push(register);
            }
        }

        registers.sort_unstable();

        for register in registers {
            self.declare_table(register, block);
        }
    }

    fn is_table_read_as_value(&self, register: u8, start: usize, end: usize) -> bool {
        self.instructions[start.min(end)..end].iter().any(|instruction| {
            registers_read(instruction).contains(&register) && !uses_only_as_store_target(instruction, register)
        })
    }

    fn table_value_read_count(&self, register: u8, from: usize) -> usize {
        let mut count = 0;

        for instruction in &self.instructions[from.min(self.instructions.len())..] {
            if registers_read(instruction).contains(&register) && !uses_only_as_store_target(instruction, register) {
                count += 1;
            }

            if registers_written(instruction).contains(&register) {
                break;
            }
        }

        count
    }

    pub(super) fn boolean_sandwich_register(&self, start: usize, end: usize) -> Option<u8> {
        let end = end.min(self.instructions.len());
        let first = (start..end.saturating_sub(1)).find(|&index| {
            let skip = self.instructions[index];
            let set = self.instructions[index + 1];

            skip.opcode == Opcode::LoadB && skip.c() != 0 && set.opcode == Opcode::LoadB && skip.a() == set.a()
        })?;
        let register = self.instructions[first].a();
        let reset_count = self.instructions[start..end]
            .iter()
            .filter(|instruction| is_false_reset(instruction, register))
            .count();

        (reset_count >= 2).then_some(register)
    }
}

fn stored_table(instruction: &Instruction) -> Option<usize> {
    match instruction.opcode {
        Opcode::SetTable | Opcode::SetTableN | Opcode::SetTableKS => Some(usize::from(instruction.b())),
        Opcode::SetList => Some(usize::from(instruction.a())),
        _ => None,
    }
}
