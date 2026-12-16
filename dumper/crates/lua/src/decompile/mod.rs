mod conditions;
mod dataflow;
mod execute;
mod expressions;
mod jumps;
mod loops;
mod merged_locals;
mod registers;
mod short_circuit;
mod statements;
mod tables;
mod values;

use std::collections::{HashMap, HashSet};

use crate::chunk::{Chunk, Constant, Function, import_constants};
use crate::instruction::{Instruction, Opcode, decode};
use crate::syntax::{DecompiledFunction, Expression, TableItem};

use dataflow::is_conditional_jump;

pub fn decompile_functions(chunk: &Chunk) -> Vec<DecompiledFunction> {
    (0..chunk.functions.len())
        .map(|index| Decompiler::new(chunk, index).run())
        .collect()
}

#[derive(Clone)]
enum RegisterValue {
    Expression(Expression),
    Table(Vec<TableItem>),
}

struct Decompiler<'a> {
    chunk: &'a Chunk,
    function: &'a Function,
    instructions: Vec<Instruction>,
    instruction_at_pc: Vec<Option<usize>>,
    registers: Vec<Option<RegisterValue>>,
    open_results_start: Option<usize>,
    pending_method_calls: HashMap<usize, (Expression, String)>,
    next_local: usize,
    is_partial: bool,
    loop_exit_pcs: Vec<usize>,
    loop_continue_pcs: Vec<usize>,
    promoted_registers: HashSet<u8>,
    loop_end_by_header: HashMap<usize, usize>,
    merge_pcs: Vec<Option<usize>>,
    is_inlining_calls: bool,
    consumed_guard_jumps: HashSet<usize>,
}

impl<'a> Decompiler<'a> {
    fn new(chunk: &'a Chunk, function_index: usize) -> Self {
        let function = &chunk.functions[function_index];
        let instructions = decode(&function.code);
        let mut instruction_at_pc = vec![None; function.code.len()];
        for (index, instruction) in instructions.iter().enumerate() {
            instruction_at_pc[instruction.pc] = Some(index);
        }

        let loop_end_by_header = find_loops(&instructions, &instruction_at_pc);
        let register_count = usize::from(function.max_stack_size) + 2;

        Self {
            chunk,
            function,
            instructions,
            instruction_at_pc,
            registers: vec![None; register_count],
            open_results_start: None,
            pending_method_calls: HashMap::new(),
            next_local: 0,
            is_partial: false,
            loop_exit_pcs: Vec::new(),
            loop_continue_pcs: Vec::new(),
            promoted_registers: HashSet::new(),
            loop_end_by_header,
            merge_pcs: Vec::new(),
            is_inlining_calls: false,
            consumed_guard_jumps: HashSet::new(),
        }
    }

    fn run(mut self) -> DecompiledFunction {
        let parameters = (0..usize::from(self.function.parameter_count))
            .map(|register| {
                let name = parameter_name(register);
                self.set_expression(register, Expression::Name(name.clone()));

                name
            })
            .collect();
        let body = self.block(0, self.instructions.len());

        DecompiledFunction {
            parameters,
            is_vararg: self.function.is_vararg,
            body,
            is_partial: self.is_partial,
        }
    }

    fn index_of_pc(&self, pc: usize) -> Option<usize> {
        self.instruction_at_pc.get(pc).copied().flatten()
    }

    fn pc_at(&self, index: usize) -> usize {
        self.instructions
            .get(index)
            .map_or(self.function.code.len(), |instruction| instruction.pc)
    }

    fn is_parameter(&self, register: usize) -> bool {
        register < usize::from(self.function.parameter_count)
    }

    fn is_stable(&self, register: usize) -> bool {
        self.is_parameter(register) || self.promoted_registers.contains(&(register as u8))
    }

    fn set_expression(&mut self, register: usize, expression: Expression) {
        if let Some(slot) = self.registers.get_mut(register) {
            *slot = Some(RegisterValue::Expression(expression));
        }
    }

    fn set_table(&mut self, register: usize, items: Vec<TableItem>) {
        if let Some(slot) = self.registers.get_mut(register) {
            *slot = Some(RegisterValue::Table(items));
        }
    }

    fn holds_table(&self, register: usize) -> bool {
        matches!(self.registers.get(register), Some(Some(RegisterValue::Table(_))))
    }

    fn value(&self, register: usize) -> Expression {
        match self.registers.get(register) {
            Some(Some(RegisterValue::Expression(expression))) => expression.clone(),
            Some(Some(RegisterValue::Table(items))) => Expression::Table(items.clone()),
            _ => Expression::Name(format!("r{register}")),
        }
    }

    fn new_local_name(&mut self) -> String {
        let name = format!("v{}", self.next_local);
        self.next_local += 1;

        name
    }

    fn is_enclosing_merge(&self, pc: usize) -> bool {
        for merge_pc in self.merge_pcs.iter().rev() {
            let Some(merge_pc) = merge_pc else { return false };

            if *merge_pc == pc {
                return true;
            }
        }

        false
    }

    fn constant(&self, index: usize) -> Expression {
        match self.function.constants.get(index) {
            None => Expression::Raw(format!("--[[K{index}?]]nil")),
            Some(Constant::Nil) => Expression::Nil,
            Some(Constant::Boolean(value)) => Expression::Boolean(*value),
            Some(Constant::Number(value)) => Expression::Number(*value),
            Some(Constant::String(string)) => Expression::String(self.chunk.string(*string).to_vec()),
            Some(Constant::Import(import)) => self.import(*import),
            Some(Constant::Table(_)) => Expression::Table(Vec::new()),
            Some(Constant::Closure(function)) => Expression::Closure(*function),
            Some(Constant::Vector(components)) => vector(components),
        }
    }

    fn import(&self, import: u32) -> Expression {
        let mut names = import_constants(import).map(|index| match self.function.constants.get(index) {
            Some(Constant::String(string)) => String::from_utf8_lossy(self.chunk.string(*string)).into_owned(),
            _ => format!("k{index}"),
        });

        let Some(first) = names.next().filter(|first| !first.is_empty()) else {
            return Expression::Raw(format!("--[[import {import:#x}]]nil"));
        };

        names.fold(Expression::Name(first), |object, name| {
            Expression::Field(Box::new(object), name)
        })
    }

    fn constant_name(&self, index: usize) -> String {
        match self.function.constants.get(index) {
            Some(Constant::String(string)) => String::from_utf8_lossy(self.chunk.string(*string)).into_owned(),
            _ => String::new(),
        }
    }

    fn constant_key(&self, index: usize) -> Vec<u8> {
        match self.function.constants.get(index) {
            Some(Constant::String(string)) => self.chunk.string(*string).to_vec(),
            _ => b"_".to_vec(),
        }
    }
}

fn find_loops(instructions: &[Instruction], instruction_at_pc: &[Option<usize>]) -> HashMap<usize, usize> {
    let mut loop_end_by_header = HashMap::new();

    for (index, instruction) in instructions.iter().enumerate() {
        let is_branch =
            matches!(instruction.opcode, Opcode::JumpBack | Opcode::Jump) || is_conditional_jump(instruction.opcode);
        if !is_branch {
            continue;
        }

        let Some(header) = instruction_at_pc.get(instruction.jump_target()).copied().flatten() else {
            continue;
        };

        if header < index {
            loop_end_by_header
                .entry(header)
                .and_modify(|end: &mut usize| *end = (*end).max(index))
                .or_insert(index);
        }
    }

    loop_end_by_header
}

fn vector(components: &[f32; 4]) -> Expression {
    let constructor = Expression::Field(Box::new(Expression::Name("vector".to_owned())), "create".to_owned());
    let arguments = components
        .iter()
        .map(|&component| Expression::Number(f64::from(component)))
        .collect();

    Expression::Call(Box::new(constructor), arguments)
}

fn parameter_name(register: usize) -> String {
    format!("p{register}")
}

fn merged_local_name(register: u8) -> String {
    format!("L{register}")
}
