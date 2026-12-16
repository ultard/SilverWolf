use crate::syntax::Expression;

use super::Decompiler;
use super::dataflow::{has_side_effect, registers_read, registers_written};

impl Decompiler<'_> {
    pub(super) fn read_count(&self, register: u8, from: usize) -> usize {
        self.read_count_between(register, from, self.instructions.len())
    }

    pub(super) fn read_count_between(&self, register: u8, start: usize, end: usize) -> usize {
        let mut count = 0;

        for instruction in &self.instructions[start.min(end)..end] {
            count += registers_read(instruction)
                .iter()
                .filter(|&&read| read == register)
                .count();

            if registers_written(instruction).contains(&register) {
                break;
            }
        }

        count
    }

    pub(super) fn is_safe_to_inline(&self, register: u8, from: usize) -> bool {
        for instruction in &self.instructions[from.min(self.instructions.len())..] {
            if registers_read(instruction).contains(&register) {
                return true;
            }

            if has_side_effect(instruction.opcode) || registers_written(instruction).contains(&register) {
                return false;
            }
        }

        false
    }

    pub(super) fn collect_values(&mut self, start: u8, count_plus_one: u8) -> Vec<Expression> {
        self.values_from(usize::from(start), count_plus_one)
    }

    pub(super) fn method_arguments(&mut self, call: usize, count_plus_one: u8) -> Vec<Expression> {
        let start = call + 2;

        if count_plus_one == 0 {
            return self.values_from(start, 0);
        }

        let count = usize::from(count_plus_one).saturating_sub(2);

        (0..count).map(|offset| self.value(start + offset)).collect()
    }

    fn values_from(&mut self, start: usize, count_plus_one: u8) -> Vec<Expression> {
        if count_plus_one != 0 {
            let count = usize::from(count_plus_one - 1);

            return (0..count).map(|offset| self.value(start + offset)).collect();
        }

        let open_start = self.open_results_start.take().unwrap_or(start);
        let mut values: Vec<Expression> = (start..open_start).map(|register| self.value(register)).collect();
        values.push(self.value(open_start));

        values
    }
}
