use crate::instruction::{Instruction, Opcode};
use crate::syntax::{BinaryOperator, Block, Expression, Statement, UnaryOperator};

use super::dataflow::{is_condition_prefix, is_conditional_jump, is_false_reset, registers_written};
use super::expressions::negate;
use super::{Decompiler, RegisterValue};

pub(super) const MAX_CHAIN_LENGTH: usize = 32;

enum IfShape {
    Plain,
    Else {
        range: (usize, usize),
        join_pc: Option<usize>,
    },
    ForcedElse {
        range: (usize, usize),
    },
    SharedTail {
        inner_jump: usize,
        tail: (usize, usize),
    },
    ContinueFromThen {
        inner_jump: usize,
    },
}

impl IfShape {
    fn else_range(&self) -> Option<(usize, usize)> {
        match self {
            IfShape::Else { range, .. } | IfShape::ForcedElse { range } => Some(*range),
            _ => None,
        }
    }
}

impl Decompiler<'_> {
    pub(super) fn speculate<T>(&mut self, speculation: impl FnOnce(&mut Self) -> T) -> T {
        let saved_registers = self.registers.clone();
        let saved_open_results_start = self.open_results_start;
        let was_inlining_calls = self.is_inlining_calls;
        self.is_inlining_calls = true;

        let result = speculation(self);

        self.registers = saved_registers;
        self.open_results_start = saved_open_results_start;
        self.is_inlining_calls = was_inlining_calls;

        result
    }

    pub(super) fn execute_quietly(&mut self, start: usize, end: usize, skipped: Option<u8>) -> bool {
        let mut statements = Block::new();

        for position in start..end {
            let instruction = self.instructions[position];

            if instruction.opcode == Opcode::LoadB && Some(instruction.a()) == skipped {
                continue;
            }

            self.execute(&instruction, &mut statements);
        }

        statements.is_empty()
    }

    pub(super) fn has_reused_call_result(&self, start: usize, end: usize) -> bool {
        (start..end).any(|position| {
            let instruction = self.instructions[position];

            instruction.opcode == Opcode::Call
                && instruction.c() != 1
                && self.read_count_between(instruction.a(), position + 1, end) > 1
        })
    }

    fn try_boolean_and_chain(&mut self, index: usize, end: usize) -> Option<usize> {
        let first = self.instructions[index];
        if !is_conditional_jump(first.opcode) {
            return None;
        }

        let chain_end = self
            .index_of_pc(first.jump_target())
            .filter(|&chain_end| chain_end > index && chain_end <= end)?;
        let sandwich = self.final_boolean_pair(chain_end);
        let register = match sandwich {
            Some(sandwich) => self.instructions[sandwich].a(),
            None => self.first_false_reset(index, chain_end)?,
        };

        let has_reset = self.instructions[index..chain_end]
            .iter()
            .any(|instruction| is_false_reset(instruction, register));
        if !has_reset {
            return None;
        }

        let terms = self.boolean_chain_terms(index, chain_end, sandwich, register)?;
        if terms.len() < 2 {
            return None;
        }

        let reuses_call_result = terms
            .iter()
            .any(|&(start, jump)| self.has_reused_call_result(start, jump + 1));
        if reuses_call_result {
            return None;
        }

        let true_leg = sandwich.map(|sandwich| sandwich + 1);
        let conditions = self.speculate(|this| this.boolean_chain_conditions(&terms, register, true_leg))?;
        let value = conditions
            .into_iter()
            .reduce(|left, right| Expression::binary(BinaryOperator::And, left, right))?;
        self.set_expression(usize::from(register), value);

        Some(chain_end)
    }

    fn final_boolean_pair(&self, chain_end: usize) -> Option<usize> {
        let sandwich = chain_end.checked_sub(2)?;
        let skip = self.instructions[sandwich];
        let set = self.instructions[sandwich + 1];
        let is_pair = skip.opcode == Opcode::LoadB
            && skip.c() != 0
            && set.opcode == Opcode::LoadB
            && skip.a() == set.a()
            && skip.b() == 0
            && set.b() != 0;

        is_pair.then_some(sandwich)
    }

    fn first_false_reset(&self, start: usize, end: usize) -> Option<u8> {
        self.instructions[start..end]
            .iter()
            .find(|instruction| instruction.opcode == Opcode::LoadB && instruction.b() == 0 && instruction.c() == 0)
            .map(Instruction::a)
    }

    fn boolean_chain_terms(
        &self,
        start: usize,
        chain_end: usize,
        sandwich: Option<usize>,
        register: u8,
    ) -> Option<Vec<(usize, usize)>> {
        let scan_end = sandwich.unwrap_or(chain_end);
        let mut terms = Vec::new();
        let mut cursor = start;

        while cursor < scan_end && terms.len() < MAX_CHAIN_LENGTH {
            let jump = (cursor..scan_end).find(|&position| is_conditional_jump(self.instructions[position].opcode));

            if !self.are_chain_operands(cursor, jump.unwrap_or(scan_end), register) {
                return None;
            }

            let Some(jump) = jump else { break };
            let target = self.index_of_pc(self.instructions[jump].jump_target());
            let leaves_chain = target == Some(chain_end)
                || (target.is_some() && (target == sandwich.map(|sandwich| sandwich + 1) || target == sandwich));
            if !leaves_chain {
                return None;
            }

            terms.push((cursor, jump));
            cursor = jump + 1;
        }

        Some(terms)
    }

    fn are_chain_operands(&self, start: usize, end: usize, register: u8) -> bool {
        self.instructions[start..end].iter().all(|instruction| {
            let is_operand =
                is_condition_prefix(instruction.opcode) && !matches!(instruction.opcode, Opcode::Jump | Opcode::JumpX);

            is_operand || is_false_reset(instruction, register)
        })
    }

    fn boolean_chain_conditions(
        &mut self,
        terms: &[(usize, usize)],
        register: u8,
        true_leg: Option<usize>,
    ) -> Option<Vec<Expression>> {
        let mut conditions = Vec::with_capacity(terms.len());

        for &(start, jump) in terms {
            if !self.execute_quietly(start, jump, Some(register)) {
                return None;
            }

            let jump = self.instructions[jump];
            let enter = self.enter_condition(&jump);
            let target = self.index_of_pc(jump.jump_target());
            let condition = if target.is_some() && target == true_leg {
                negate(enter)
            } else {
                enter
            };
            conditions.push(condition);
        }

        Some(conditions)
    }

    pub(super) fn conditional(&mut self, index: usize, end: usize, block: &mut Block) -> usize {
        let instruction = self.instructions[index];
        let condition = self.enter_condition(&instruction);
        let target_pc = instruction.jump_target();
        let target = self.index_of_pc(target_pc);

        if let Some(next) = self.try_boolean_forms(index, end, target, block) {
            return next;
        }

        if let Some(next) = self.try_or_and_value(index, end, target) {
            return next;
        }

        if let Some(recovered) = self.recover_condition(index, end) {
            return self.emit_if(
                recovered.condition,
                recovered.then_start,
                recovered.merge,
                end,
                recovered.forced_else,
                block,
            );
        }

        if self.loop_exit_pcs.last() == Some(&target_pc) {
            block.push(Statement::If {
                condition: negate(condition),
                then_block: vec![Statement::Break],
                else_block: None,
            });

            return index + 1;
        }

        if let Some(next) = self.try_guard_return(index, target, &condition, block) {
            return next;
        }

        self.branch(index, end, target, target_pc, condition, block)
    }

    fn try_boolean_forms(
        &mut self,
        index: usize,
        end: usize,
        target: Option<usize>,
        block: &mut Block,
    ) -> Option<usize> {
        let target = target.filter(|&target| target > index && target <= end)?;

        if let Some(next) = self.try_boolean_and_chain(index, end) {
            return Some(next);
        }

        let register = self.boolean_sandwich_register(index, target)?;
        if self.read_count(register, target) == 0 {
            return None;
        }

        self.is_partial = true;
        block.push(Statement::Comment("[cond: boolean value]".to_owned()));

        Some(target)
    }

    fn try_or_and_value(&mut self, index: usize, end: usize, target: Option<usize>) -> Option<usize> {
        let instruction = self.instructions[index];
        let operator = match instruction.opcode {
            Opcode::JumpIf => BinaryOperator::Or,
            Opcode::JumpIfNot => BinaryOperator::And,
            _ => return None,
        };
        let target = target.filter(|&target| target > index + 1 && target <= end)?;
        let register = instruction.a();

        if !registers_written(&self.instructions[target - 1]).contains(&register) {
            return None;
        }

        let first = self.value(usize::from(register));
        let saved_registers = self.registers.clone();
        let saved_open_results_start = self.open_results_start;

        if self.steps_without_statements(index + 1, target) {
            let second = self.value(usize::from(register));
            self.registers = saved_registers;
            self.set_expression(usize::from(register), Expression::binary(operator, first, second));

            return Some(target);
        }

        self.registers = saved_registers;
        self.open_results_start = saved_open_results_start;

        None
    }

    fn steps_without_statements(&mut self, start: usize, end: usize) -> bool {
        let mut statements = Block::new();
        let mut position = start;

        while position < end {
            let statement_count = statements.len();
            position = self.step(position, end, &mut statements);

            if statements.len() != statement_count {
                return false;
            }
        }

        position == end
    }

    fn try_guard_return(
        &mut self,
        index: usize,
        target: Option<usize>,
        condition: &Expression,
        block: &mut Block,
    ) -> Option<usize> {
        let target = self.instructions[target?];
        if target.opcode != Opcode::Return {
            return None;
        }

        let values = self.collect_values(target.a(), target.b());
        block.push(Statement::If {
            condition: negate(condition.clone()),
            then_block: vec![Statement::Return(values)],
            else_block: None,
        });
        self.consumed_guard_jumps.insert(index);

        Some(index + 1)
    }

    fn branch(
        &mut self,
        index: usize,
        end: usize,
        target: Option<usize>,
        target_pc: usize,
        condition: Expression,
        block: &mut Block,
    ) -> usize {
        let Some(target) = target else {
            return self.unresolved_branch(index, "[cond: bad target]", block);
        };

        if target <= index {
            return self.unresolved_branch(index, &format!("[cond back ->{target_pc}]"), block);
        }

        if target <= end {
            return self.emit_if(condition, index + 1, target, end, None, block);
        }

        if !self.is_enclosing_merge(target_pc) {
            return self.unresolved_branch(index, "[cond: bad target]", block);
        }

        if index + 1 < end {
            return self.emit_if(condition, index + 1, end, end, None, block);
        }

        index + 1
    }

    fn unresolved_branch(&mut self, index: usize, comment: &str, block: &mut Block) -> usize {
        self.is_partial = true;
        block.push(Statement::Comment(comment.to_owned()));

        index + 1
    }

    pub(super) fn emit_if(
        &mut self,
        condition: Expression,
        then_start: usize,
        merge: usize,
        end: usize,
        forced_else: Option<(usize, usize)>,
        block: &mut Block,
    ) -> usize {
        let shape = self.if_shape(merge, end, forced_else);
        let then_end = match shape {
            IfShape::Plain | IfShape::ForcedElse { .. } => merge,
            _ => merge - 1,
        };
        let if_end = match shape {
            IfShape::Else { range, .. } => range.1,
            IfShape::SharedTail { tail, .. } => tail.1,
            _ => merge,
        };

        self.declare_tables_used_in(then_start, if_end, block);

        let mut ranges = vec![(then_start, then_end)];
        ranges.extend(shape.else_range());
        if let IfShape::SharedTail { tail, .. } = shape {
            ranges.push(tail);
        }

        let merged = self.declare_merged_locals(&ranges, &[if_end], &[], false, block);
        let merge_pc = match shape {
            IfShape::Else {
                join_pc: Some(join_pc), ..
            } => Some(join_pc),
            _ => self.instructions.get(if_end).map(|instruction| instruction.pc),
        };
        self.merge_pcs.push(merge_pc);

        let saved_registers = self.registers.clone();
        let mut then_block = self.block(then_start, then_end);
        let else_block = self.finish_branches(&shape, &mut then_block, &saved_registers, &merged);

        self.merge_pcs.pop();
        self.registers = saved_registers;
        self.end_merged_locals(merged);
        block.push(Statement::If {
            condition,
            then_block,
            else_block,
        });

        if_end
    }

    fn finish_branches(
        &mut self,
        shape: &IfShape,
        then_block: &mut Block,
        saved_registers: &[Option<RegisterValue>],
        merged: &super::merged_locals::MergedLocals,
    ) -> Option<Block> {
        match *shape {
            IfShape::SharedTail { inner_jump, tail } => {
                let inner_condition = self.enter_condition(&self.instructions[inner_jump]);
                self.registers = saved_registers.to_vec();
                let mut shared = self.block(tail.0, tail.1);
                self.assign_merged_locals(merged, &mut shared);
                then_block.push(Statement::If {
                    condition: inner_condition,
                    then_block: shared.clone(),
                    else_block: None,
                });
                self.assign_merged_locals(merged, then_block);

                Some(shared)
            }
            IfShape::ContinueFromThen { inner_jump } => {
                let jump_condition = negate(self.enter_condition(&self.instructions[inner_jump]));
                then_block.push(Statement::If {
                    condition: jump_condition,
                    then_block: vec![Statement::Continue],
                    else_block: None,
                });
                self.assign_merged_locals(merged, then_block);

                None
            }
            IfShape::Else { range, .. } | IfShape::ForcedElse { range } => {
                self.assign_merged_locals(merged, then_block);
                self.registers = saved_registers.to_vec();
                let mut else_block = self.block(range.0, range.1);
                self.assign_merged_locals(merged, &mut else_block);

                Some(else_block)
            }
            IfShape::Plain => {
                self.assign_merged_locals(merged, then_block);

                None
            }
        }
    }

    fn if_shape(&self, merge: usize, end: usize, forced_else: Option<(usize, usize)>) -> IfShape {
        if let Some(range) = forced_else {
            return IfShape::ForcedElse { range };
        }

        if merge == 0 || merge > self.instructions.len() {
            return IfShape::Plain;
        }

        let last = self.instructions[merge - 1];
        let target_pc = last.jump_target();
        if self.loop_exit_pcs.last() == Some(&target_pc) {
            return IfShape::Plain;
        }

        let Some(target) = self.index_of_pc(target_pc).filter(|&target| target > merge) else {
            return IfShape::Plain;
        };

        if last.opcode == Opcode::Jump {
            return self.else_shape(merge, end, target, target_pc);
        }

        if !is_conditional_jump(last.opcode) {
            return IfShape::Plain;
        }

        if target <= end {
            return IfShape::SharedTail {
                inner_jump: merge - 1,
                tail: (merge, target),
            };
        }

        if self.loop_continue_pcs.last() == Some(&target_pc) {
            return IfShape::ContinueFromThen { inner_jump: merge - 1 };
        }

        IfShape::Plain
    }

    fn else_shape(&self, merge: usize, end: usize, target: usize, target_pc: usize) -> IfShape {
        if target <= end {
            return IfShape::Else {
                range: (merge, target),
                join_pc: None,
            };
        }

        if merge < end && self.is_enclosing_merge(target_pc) {
            return IfShape::Else {
                range: (merge, end),
                join_pc: Some(target_pc),
            };
        }

        IfShape::Plain
    }

    pub(super) fn enter_condition(&self, instruction: &Instruction) -> Expression {
        let tested = self.value(usize::from(instruction.a()));
        let compared = || self.value(instruction.aux as usize);
        let is_negated = instruction.aux >> 31 != 0;
        let constant_comparison = if is_negated {
            BinaryOperator::Equal
        } else {
            BinaryOperator::NotEqual
        };

        match instruction.opcode {
            Opcode::JumpIf => Expression::unary(UnaryOperator::Not, tested),
            Opcode::JumpIfNot => tested,
            Opcode::JumpIfEq => Expression::binary(BinaryOperator::NotEqual, tested, compared()),
            Opcode::JumpIfNotEq => Expression::binary(BinaryOperator::Equal, tested, compared()),
            Opcode::JumpIfLe => Expression::binary(BinaryOperator::Greater, tested, compared()),
            Opcode::JumpIfNotLe => Expression::binary(BinaryOperator::LessOrEqual, tested, compared()),
            Opcode::JumpIfLt => Expression::binary(BinaryOperator::GreaterOrEqual, tested, compared()),
            Opcode::JumpIfNotLt => Expression::binary(BinaryOperator::Less, tested, compared()),
            Opcode::JumpXEqKNil => Expression::binary(constant_comparison, tested, Expression::Nil),
            Opcode::JumpXEqKB => Expression::binary(
                constant_comparison,
                tested,
                Expression::Boolean(instruction.aux & 1 != 0),
            ),
            Opcode::JumpXEqKN | Opcode::JumpXEqKS => {
                let constant = self.constant((instruction.aux & 0x00ff_ffff) as usize);
                Expression::binary(constant_comparison, tested, constant)
            }
            _ => Expression::Raw("--[[cond?]]true".to_owned()),
        }
    }
}
