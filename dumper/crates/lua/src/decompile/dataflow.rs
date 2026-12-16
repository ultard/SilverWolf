use crate::instruction::{Instruction, Opcode};
use crate::syntax::BinaryOperator;

pub fn is_conditional_jump(opcode: Opcode) -> bool {
    matches!(
        opcode,
        Opcode::JumpIf
            | Opcode::JumpIfNot
            | Opcode::JumpIfEq
            | Opcode::JumpIfLe
            | Opcode::JumpIfLt
            | Opcode::JumpIfNotEq
            | Opcode::JumpIfNotLe
            | Opcode::JumpIfNotLt
            | Opcode::JumpXEqKNil
            | Opcode::JumpXEqKB
            | Opcode::JumpXEqKN
            | Opcode::JumpXEqKS
    )
}

pub fn is_short_circuit_operand(opcode: Opcode) -> bool {
    matches!(
        opcode,
        Opcode::Nop
            | Opcode::Coverage
            | Opcode::LoadNil
            | Opcode::LoadB
            | Opcode::LoadN
            | Opcode::LoadK
            | Opcode::LoadKX
            | Opcode::Move
            | Opcode::GetGlobal
            | Opcode::GetUpval
            | Opcode::GetImport
            | Opcode::GetTable
            | Opcode::GetTableN
            | Opcode::GetTableKS
            | Opcode::Add
            | Opcode::Sub
            | Opcode::Mul
            | Opcode::Div
            | Opcode::Idiv
            | Opcode::Mod
            | Opcode::Pow
            | Opcode::AddK
            | Opcode::SubK
            | Opcode::MulK
            | Opcode::DivK
            | Opcode::IdivK
            | Opcode::ModK
            | Opcode::PowK
            | Opcode::Band
            | Opcode::Bor
            | Opcode::BandK
            | Opcode::BorK
            | Opcode::And
            | Opcode::Or
            | Opcode::AndK
            | Opcode::OrK
            | Opcode::Concat
            | Opcode::Not
            | Opcode::Minus
            | Opcode::Length
    )
}

pub fn is_pure_value(opcode: Opcode) -> bool {
    is_short_circuit_operand(opcode)
        || is_conditional_jump(opcode)
        || matches!(opcode, Opcode::NewTable | Opcode::DupTable | Opcode::Jump)
}

pub fn is_condition_prefix(opcode: Opcode) -> bool {
    is_pure_value(opcode)
        || matches!(
            opcode,
            Opcode::Call
                | Opcode::NameCall
                | Opcode::FastCall
                | Opcode::FastCall1
                | Opcode::FastCall2
                | Opcode::FastCall2K
        )
}

pub fn has_side_effect(opcode: Opcode) -> bool {
    is_conditional_jump(opcode)
        || matches!(
            opcode,
            Opcode::Call
                | Opcode::NameCall
                | Opcode::SetGlobal
                | Opcode::SetUpval
                | Opcode::SetTable
                | Opcode::SetTableN
                | Opcode::SetTableKS
                | Opcode::SetList
                | Opcode::Return
                | Opcode::Jump
                | Opcode::JumpBack
                | Opcode::JumpX
                | Opcode::ForNPrep
                | Opcode::ForNLoop
                | Opcode::ForGPrep
                | Opcode::ForGPrepInext
                | Opcode::ForGPrepNext
                | Opcode::ForGLoop
        )
}

pub fn registers_read(instruction: &Instruction) -> Vec<u8> {
    let a = instruction.a();
    let b = instruction.b();
    let c = instruction.c();

    match instruction.opcode {
        Opcode::Move | Opcode::Not | Opcode::Minus | Opcode::Length => vec![b],
        Opcode::SetUpval | Opcode::SetGlobal => vec![a],
        Opcode::GetTable => vec![b, c],
        Opcode::SetTable => vec![a, b, c],
        Opcode::GetTableN | Opcode::GetTableKS => vec![b],
        Opcode::SetTableN | Opcode::SetTableKS => vec![a, b],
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
        | Opcode::Or => vec![b, c],
        Opcode::Concat => (b..=c).collect(),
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
        | Opcode::OrK => vec![b],
        Opcode::Return if b == 0 => vec![a],
        Opcode::Return => (a..a.saturating_add(b - 1)).collect(),
        Opcode::Call if b == 0 => vec![a, a.saturating_add(1)],
        Opcode::Call => (a..a.saturating_add(b)).collect(),
        Opcode::NameCall => vec![b],
        Opcode::JumpIf
        | Opcode::JumpIfNot
        | Opcode::JumpXEqKNil
        | Opcode::JumpXEqKB
        | Opcode::JumpXEqKN
        | Opcode::JumpXEqKS => vec![a],
        Opcode::JumpIfEq
        | Opcode::JumpIfLe
        | Opcode::JumpIfLt
        | Opcode::JumpIfNotEq
        | Opcode::JumpIfNotLe
        | Opcode::JumpIfNotLt => vec![a, instruction.aux as u8],
        _ => Vec::new(),
    }
}

pub fn registers_written(instruction: &Instruction) -> Vec<u8> {
    let a = instruction.a();

    match instruction.opcode {
        Opcode::LoadNil
        | Opcode::LoadB
        | Opcode::LoadN
        | Opcode::LoadK
        | Opcode::LoadKX
        | Opcode::Move
        | Opcode::GetGlobal
        | Opcode::GetUpval
        | Opcode::GetImport
        | Opcode::GetTable
        | Opcode::GetTableN
        | Opcode::GetTableKS
        | Opcode::NewClosure
        | Opcode::DupClosure
        | Opcode::NewTable
        | Opcode::DupTable
        | Opcode::Add
        | Opcode::Sub
        | Opcode::Mul
        | Opcode::Div
        | Opcode::Idiv
        | Opcode::Mod
        | Opcode::Pow
        | Opcode::Band
        | Opcode::Bor
        | Opcode::And
        | Opcode::Or
        | Opcode::AddK
        | Opcode::SubK
        | Opcode::MulK
        | Opcode::DivK
        | Opcode::IdivK
        | Opcode::ModK
        | Opcode::PowK
        | Opcode::BandK
        | Opcode::BorK
        | Opcode::AndK
        | Opcode::OrK
        | Opcode::Concat
        | Opcode::Not
        | Opcode::Minus
        | Opcode::Length
        | Opcode::GetVarargs => vec![a],
        Opcode::NameCall => vec![a, a.saturating_add(1)],
        Opcode::Call if instruction.c() != 1 => vec![a],
        _ => Vec::new(),
    }
}

pub fn binary_operator(opcode: Opcode) -> BinaryOperator {
    match opcode {
        Opcode::Sub | Opcode::SubK => BinaryOperator::Subtract,
        Opcode::Mul | Opcode::MulK => BinaryOperator::Multiply,
        Opcode::Div | Opcode::DivK => BinaryOperator::Divide,
        Opcode::Idiv | Opcode::IdivK => BinaryOperator::FloorDivide,
        Opcode::Mod | Opcode::ModK => BinaryOperator::Modulo,
        Opcode::Pow | Opcode::PowK => BinaryOperator::Power,
        Opcode::Band | Opcode::BandK => BinaryOperator::BitwiseAnd,
        Opcode::Bor | Opcode::BorK => BinaryOperator::BitwiseOr,
        Opcode::And | Opcode::AndK => BinaryOperator::And,
        Opcode::Or | Opcode::OrK => BinaryOperator::Or,
        _ => BinaryOperator::Add,
    }
}

pub fn is_false_reset(instruction: &Instruction, register: u8) -> bool {
    instruction.opcode == Opcode::LoadB && instruction.a() == register && instruction.b() == 0 && instruction.c() == 0
}

pub fn uses_only_as_store_target(instruction: &Instruction, register: u8) -> bool {
    let a = instruction.a();
    let b = instruction.b();
    let c = instruction.c();

    match instruction.opcode {
        Opcode::SetTable => b == register && a != register && c != register,
        Opcode::SetTableN | Opcode::SetTableKS => b == register && a != register,
        Opcode::SetList => a == register,
        _ => false,
    }
}
