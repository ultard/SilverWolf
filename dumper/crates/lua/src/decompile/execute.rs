use crate::chunk::Constant;
use crate::instruction::{Instruction, Opcode};
use crate::syntax::{BinaryOperator, Block, Expression, Statement, TableItem, UnaryOperator};

use super::Decompiler;
use super::dataflow::binary_operator;
use super::expressions::has_call;

impl Decompiler<'_> {
    pub(super) fn execute(&mut self, instruction: &Instruction, block: &mut Block) {
        let a = usize::from(instruction.a());
        let b = usize::from(instruction.b());
        let c = usize::from(instruction.c());
        let d = instruction.d() as usize;
        let aux = instruction.aux as usize;

        match instruction.opcode {
            Opcode::Nop
            | Opcode::Coverage
            | Opcode::PrepVarargs
            | Opcode::CloseUpvals
            | Opcode::Capture
            | Opcode::NativeCall
            | Opcode::Break
            | Opcode::FastCall
            | Opcode::FastCall1
            | Opcode::FastCall2
            | Opcode::FastCall2K => {}
            Opcode::LoadNil => self.define(a, Expression::Nil, block),
            Opcode::LoadB => self.define(a, Expression::Boolean(b != 0), block),
            Opcode::LoadN => self.define(a, Expression::Number(f64::from(instruction.d())), block),
            Opcode::LoadK | Opcode::GetImport => self.define(a, self.constant(d), block),
            Opcode::LoadKX => self.define(a, self.constant(aux), block),
            Opcode::Move => self.move_register(a, b, instruction, block),
            Opcode::GetGlobal => self.define(a, Expression::Name(self.constant_name(aux)), block),
            Opcode::SetGlobal => {
                let global = Expression::Name(self.constant_name(aux));
                block.push(Statement::Assign(vec![global], vec![self.value(a)]));
            }
            Opcode::GetUpval => self.define(a, Expression::Upvalue(b), block),
            Opcode::SetUpval => block.push(Statement::Assign(vec![Expression::Upvalue(b)], vec![self.value(a)])),
            Opcode::GetTable => {
                let field = Expression::index(self.value(b), self.value(c));
                self.define_loaded_field(a, field, instruction, block);
            }
            Opcode::GetTableN => {
                let field = Expression::index(self.value(b), array_index(c));
                self.define_loaded_field(a, field, instruction, block);
            }
            Opcode::GetTableKS => {
                let field = Expression::member(self.value(b), &self.constant_key(aux));
                self.define_loaded_field(a, field, instruction, block);
            }
            Opcode::SetTable => self.store(b, self.value(c), self.value(a), block),
            Opcode::SetTableN => self.store(b, array_index(c), self.value(a), block),
            Opcode::SetTableKS => self.store_named(b, &self.constant_key(aux), self.value(a), block),
            Opcode::NewClosure => {
                let function = self.function.children.get(d).copied().unwrap_or(0);
                self.define(a, Expression::Closure(function), block);
            }
            Opcode::DupClosure => {
                let closure = match self.function.constants.get(d) {
                    Some(Constant::Closure(function)) => Expression::Closure(*function),
                    _ => Expression::Raw("--[[dupclosure?]]nil".to_owned()),
                };
                self.define(a, closure, block);
            }
            Opcode::NameCall => {
                let method = String::from_utf8_lossy(&self.constant_key(aux)).into_owned();
                self.pending_method_calls.insert(a, (self.value(b), method));
            }
            Opcode::Call => self.call(instruction, block),
            Opcode::NewTable | Opcode::DupTable => self.new_table(instruction, block),
            Opcode::SetList => self.set_list(instruction, block),
            Opcode::GetVarargs => self.get_varargs(a, instruction.b()),
            Opcode::Add
            | Opcode::Sub
            | Opcode::Mul
            | Opcode::Div
            | Opcode::Idiv
            | Opcode::Mod
            | Opcode::Pow
            | Opcode::Band
            | Opcode::Bor
            | Opcode::And
            | Opcode::Or => {
                let operation = Expression::binary(binary_operator(instruction.opcode), self.value(b), self.value(c));
                self.define(a, operation, block);
            }
            Opcode::AddK
            | Opcode::SubK
            | Opcode::MulK
            | Opcode::DivK
            | Opcode::IdivK
            | Opcode::ModK
            | Opcode::PowK
            | Opcode::BandK
            | Opcode::BorK
            | Opcode::AndK
            | Opcode::OrK => {
                let operation =
                    Expression::binary(binary_operator(instruction.opcode), self.value(b), self.constant(c));
                self.define(a, operation, block);
            }
            Opcode::Concat => self.define(a, self.concatenation(b, c), block),
            Opcode::Not => self.define(a, Expression::unary(UnaryOperator::Not, self.value(b)), block),
            Opcode::Minus => self.define(a, Expression::unary(UnaryOperator::Negate, self.value(b)), block),
            Opcode::Length => self.define(a, Expression::unary(UnaryOperator::Length, self.value(b)), block),
            _ => {
                self.is_partial = true;
                block.push(Statement::Comment(format!(
                    "[unhandled] {} (pc {})",
                    instruction.opcode.mnemonic(),
                    instruction.pc
                )));
            }
        }
    }

    fn move_register(&mut self, target: usize, source: usize, instruction: &Instruction, block: &mut Block) {
        let value = self.value(source);
        let from = self.index_of_pc(instruction.pc).map_or(0, |index| index + 1);
        let is_read_again = self.read_count(target as u8, from) > 1;

        if self.is_stable(target) || !has_call(&value) || !is_read_again {
            self.define(target, value, block);
            return;
        }

        let name = self.new_local_name();
        block.push(Statement::Local(vec![name.clone()], vec![value]));
        self.set_expression(target, Expression::Name(name.clone()));
        self.set_expression(source, Expression::Name(name));
    }

    fn call(&mut self, instruction: &Instruction, block: &mut Block) {
        let register = usize::from(instruction.a());
        let argument_count = instruction.b();
        let call = match self.pending_method_calls.remove(&register) {
            Some((object, method)) => {
                let arguments = self.method_arguments(register, argument_count);
                Expression::MethodCall(Box::new(object), method, arguments)
            }
            None => {
                let function = self.value(register);
                let arguments = self.collect_values(instruction.a().wrapping_add(1), argument_count);
                Expression::Call(Box::new(function), arguments)
            }
        };

        match instruction.c() {
            0 => {
                self.open_results_start = Some(register);
                self.set_expression(register, call);
            }
            1 => block.push(Statement::Call(call)),
            2 => self.single_result(register, call, instruction, block),
            result_count_plus_one => {
                let names: Vec<String> = (1..result_count_plus_one).map(|_| self.new_local_name()).collect();
                block.push(Statement::Local(names.clone(), vec![call]));

                for (offset, name) in names.into_iter().enumerate() {
                    self.set_expression(register + offset, Expression::Name(name));
                }
            }
        }
    }

    fn single_result(&mut self, register: usize, call: Expression, instruction: &Instruction, block: &mut Block) {
        if self.is_inlining_calls {
            self.set_expression(register, call);
            return;
        }

        if self.is_stable(register) {
            self.define(register, call, block);
            return;
        }

        let from = self.index_of_pc(instruction.pc).map_or(0, |index| index + 1);
        let can_inline = self.read_count(register as u8, from) <= 1 && self.is_safe_to_inline(register as u8, from);

        if can_inline {
            self.set_expression(register, call);
            return;
        }

        let name = self.new_local_name();
        block.push(Statement::Local(vec![name.clone()], vec![call]));
        self.set_expression(register, Expression::Name(name));
    }

    fn get_varargs(&mut self, register: usize, count_plus_one: u8) {
        if count_plus_one == 0 {
            self.open_results_start = Some(register);
            self.set_expression(register, Expression::Vararg);
            return;
        }

        for offset in 0..usize::from(count_plus_one) - 1 {
            self.set_expression(register + offset, Expression::Vararg);
        }
    }

    fn concatenation(&self, first: usize, last: usize) -> Expression {
        (first..last).rev().fold(self.value(last), |right, register| {
            Expression::binary(BinaryOperator::Concatenate, self.value(register), right)
        })
    }

    fn store(&mut self, table: usize, key: Expression, value: Expression, block: &mut Block) {
        let target = Expression::index(self.value(table), key.clone());
        self.store_item(table, target, value.clone(), TableItem::Keyed(key, value), block);
    }

    fn store_named(&mut self, table: usize, key: &[u8], value: Expression, block: &mut Block) {
        let target = Expression::member(self.value(table), key);
        let item = match std::str::from_utf8(key) {
            Ok(name) => TableItem::Named(name.to_owned(), value.clone()),
            Err(_) => TableItem::Keyed(Expression::String(key.to_vec()), value.clone()),
        };

        self.store_item(table, target, value, item, block);
    }
}

/// `GETTABLEN` and `SETTABLEN` encode the array index minus one.
fn array_index(encoded: usize) -> Expression {
    Expression::Number((encoded + 1) as f64)
}
