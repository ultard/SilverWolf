use crate::instruction::Opcode;
use crate::syntax::{BinaryOperator, Expression};

use super::Decompiler;
use super::conditions::MAX_CHAIN_LENGTH;
use super::dataflow::{is_condition_prefix, is_conditional_jump, is_short_circuit_operand, registers_written};
use super::expressions::{has_call, negate, short_circuit};

const MAX_CONDITION_DEPTH: u32 = 64;

pub(super) struct RecoveredIf {
    pub condition: Expression,
    pub then_start: usize,
    pub merge: usize,
    pub forced_else: Option<(usize, usize)>,
}

#[derive(Clone, Copy)]
struct Term {
    start: usize,
    jump: usize,
    target: usize,
}

#[derive(Clone, Copy, Debug)]
enum TermTarget {
    Then,
    Merge,
    Term(usize),
}

struct TwoExitCondition {
    then_start: usize,
    merge: usize,
    emitted_merge: usize,
    targets: Vec<TermTarget>,
}

struct SharedBeforeThen {
    term_count: usize,
    shared_start: usize,
    then_start: usize,
    end: usize,
}

impl Decompiler<'_> {
    pub(super) fn recover_condition(&mut self, index: usize, end: usize) -> Option<RecoveredIf> {
        let terms = self.condition_terms(index, end);
        if terms.len() < 2 {
            return None;
        }

        let two_exit = self.best_two_exit_condition(index, end, &terms);
        let shared_before_then = self.shared_before_then(end, &terms);

        let (then_start, merge, targets, forced_else) = match (two_exit, shared_before_then) {
            (Some(two_exit), Some(shared)) if shared.term_count > two_exit.targets.len() => shared.into_parts(),
            (Some(two_exit), _) => (two_exit.then_start, two_exit.emitted_merge, two_exit.targets, None),
            (None, Some(shared)) => shared.into_parts(),
            (None, None) => return None,
        };
        let terms = &terms[..targets.len()];

        if self.has_reused_call_result(index, then_start.min(self.instructions.len())) {
            return None;
        }

        let condition_end = forced_else.map_or(then_start, |(shared_start, _)| shared_start);
        let (condition, shared_values) = self.speculate(|this| {
            let conditions = this.term_conditions(terms)?;
            let shared_values = this.values_read_by_branches(index, condition_end, then_start, merge)?;
            let condition = match forced_else {
                Some(_) => shared_before_then_condition(conditions),
                None => term_condition(&conditions, &targets, 0, 0),
            };

            Some((condition?, shared_values))
        })?;

        for (register, value) in shared_values {
            self.set_expression(register, value);
        }

        Some(RecoveredIf {
            condition,
            then_start,
            merge,
            forced_else,
        })
    }

    fn condition_terms(&self, index: usize, end: usize) -> Vec<Term> {
        let mut terms = Vec::new();
        let mut cursor = index;

        while cursor < end && terms.len() < MAX_CHAIN_LENGTH {
            let jump = (cursor..end).find(|&position| {
                let opcode = self.instructions[position].opcode;

                is_conditional_jump(opcode)
                    || matches!(opcode, Opcode::Jump | Opcode::JumpX)
                    || !is_condition_prefix(opcode)
            });
            let Some(jump) = jump.filter(|&jump| is_conditional_jump(self.instructions[jump].opcode)) else {
                break;
            };
            let Some(target) = self
                .index_of_pc(self.instructions[jump].jump_target())
                .filter(|&target| target > jump)
            else {
                break;
            };

            terms.push(Term {
                start: cursor,
                jump,
                target,
            });
            cursor = jump + 1;
        }

        terms
    }

    fn best_two_exit_condition(&self, index: usize, end: usize, terms: &[Term]) -> Option<TwoExitCondition> {
        let mut best: Option<TwoExitCondition> = None;

        for count in 2..=terms.len() {
            let Some(candidate) = self.two_exit_condition(index, end, count, terms) else {
                continue;
            };

            let is_better = best.as_ref().is_none_or(|best| {
                candidate.merge < best.merge || (candidate.merge == best.merge && count > best.targets.len())
            });
            if is_better {
                best = Some(candidate);
            }
        }

        let mut best = best?;

        while best.targets.len() < terms.len() {
            let next_jump = terms[best.targets.len()].jump;
            if next_jump < best.then_start || next_jump >= best.merge {
                break;
            }

            let computes_operands = self.instructions[best.then_start..next_jump]
                .iter()
                .all(|instruction| is_short_circuit_operand(instruction.opcode));
            if !computes_operands {
                break;
            }

            let Some(extended) = self.two_exit_condition(index, end, best.targets.len() + 1, terms) else {
                break;
            };

            best = extended;
        }

        Some(best)
    }

    fn two_exit_condition(&self, index: usize, end: usize, count: usize, terms: &[Term]) -> Option<TwoExitCondition> {
        if count < 2 || count > terms.len() {
            return None;
        }

        let terms = &terms[..count];
        let then_start = terms[count - 1].jump + 1;
        let merge = terms.iter().map(|term| term.target).max()?;
        if then_start >= merge {
            return None;
        }

        let emitted_merge = if merge > end {
            self.enclosing_exit(then_start, end, merge)?
        } else {
            merge
        };
        let targets = terms
            .iter()
            .map(|term| {
                if term.target == then_start {
                    return Some(TermTarget::Then);
                }

                if term.target == merge {
                    return Some(TermTarget::Merge);
                }

                if term.target <= index || term.target >= then_start {
                    return None;
                }

                terms
                    .iter()
                    .position(|other| other.start == term.target)
                    .map(TermTarget::Term)
            })
            .collect::<Option<Vec<_>>>()?;

        Some(TwoExitCondition {
            then_start,
            merge,
            emitted_merge,
            targets,
        })
    }

    fn enclosing_exit(&self, then_start: usize, end: usize, merge: usize) -> Option<usize> {
        let merge_pc = self.instructions.get(merge)?.pc;
        if !self.is_enclosing_merge(merge_pc) {
            return None;
        }

        let exit = self.instructions.get(end).filter(|_| end > then_start)?;
        let jumps_to_merge = exit.opcode == Opcode::Jump && self.index_of_pc(exit.jump_target()) == Some(merge);

        jumps_to_merge.then_some(end)
    }

    fn shared_before_then(&self, end: usize, terms: &[Term]) -> Option<SharedBeforeThen> {
        let continue_pc = *self.loop_continue_pcs.last()?;

        for count in (2..=terms.len()).rev() {
            let shared_start = terms[count - 1].jump + 1;
            let then_start = terms[count - 1].target;
            if then_start <= shared_start || then_start > end {
                continue;
            }

            if terms[..count - 1].iter().any(|term| term.target != shared_start) {
                continue;
            }

            if !self.continues_numeric_loop(then_start - 1, continue_pc) {
                continue;
            }

            let continue_index = self
                .index_of_pc(continue_pc)
                .filter(|&continue_index| continue_index > then_start && continue_index < end);
            let condition_end = continue_index.unwrap_or(end);
            if then_start >= condition_end {
                continue;
            }

            return Some(SharedBeforeThen {
                term_count: count,
                shared_start,
                then_start,
                end: condition_end,
            });
        }

        None
    }

    fn continues_numeric_loop(&self, index: usize, continue_pc: usize) -> bool {
        let instruction = self.instructions[index];
        if !matches!(instruction.opcode, Opcode::Jump | Opcode::JumpX) || instruction.branch_target() != continue_pc {
            return false;
        }

        self.index_of_pc(continue_pc)
            .is_some_and(|continue_index| self.instructions[continue_index].opcode == Opcode::ForNLoop)
    }

    fn term_conditions(&mut self, terms: &[Term]) -> Option<Vec<Expression>> {
        let mut conditions = Vec::with_capacity(terms.len());

        for term in terms {
            if !self.execute_quietly(term.start, term.jump, None) {
                return None;
            }

            conditions.push(negate(self.enter_condition(&self.instructions[term.jump])));
        }

        Some(conditions)
    }

    fn values_read_by_branches(
        &self,
        start: usize,
        condition_end: usize,
        then_start: usize,
        merge: usize,
    ) -> Option<Vec<(usize, Expression)>> {
        let mut values: Vec<(usize, Expression)> = Vec::new();
        let condition_end = condition_end.min(self.instructions.len());

        for instruction in &self.instructions[start.min(condition_end)..condition_end] {
            for register in registers_written(instruction) {
                let is_read = self.read_count(register, then_start) >= 1 || self.read_count(register, merge) >= 1;
                if !is_read {
                    continue;
                }

                let value = self.value(usize::from(register));
                if has_call(&value) {
                    return None;
                }

                if !values.iter().any(|(known, _)| *known == usize::from(register)) {
                    values.push((usize::from(register), value));
                }
            }
        }

        Some(values)
    }
}

impl SharedBeforeThen {
    fn into_parts(self) -> (usize, usize, Vec<TermTarget>, Option<(usize, usize)>) {
        let mut targets = vec![TermTarget::Merge; self.term_count - 1];
        targets.push(TermTarget::Then);

        (
            self.then_start,
            self.end,
            targets,
            Some((self.shared_start, self.then_start)),
        )
    }
}

fn term_condition(conditions: &[Expression], targets: &[TermTarget], term: usize, depth: u32) -> Option<Expression> {
    if depth > MAX_CONDITION_DEPTH || term >= conditions.len() {
        return None;
    }

    let when_jumping = match targets[term] {
        TermTarget::Then => Expression::Boolean(true),
        TermTarget::Merge => Expression::Boolean(false),
        TermTarget::Term(target) if target > term => term_condition(conditions, targets, target, depth + 1)?,
        TermTarget::Term(_) => return None,
    };
    let when_falling_through = if term + 1 == conditions.len() {
        Expression::Boolean(true)
    } else {
        term_condition(conditions, targets, term + 1, depth + 1)?
    };

    Some(short_circuit(
        conditions[term].clone(),
        when_jumping,
        when_falling_through,
    ))
}

fn shared_before_then_condition(mut conditions: Vec<Expression>) -> Option<Expression> {
    let last = conditions.pop()?;

    Some(conditions.into_iter().rev().fold(last, |condition, term| {
        Expression::binary(BinaryOperator::And, negate(term), condition)
    }))
}
