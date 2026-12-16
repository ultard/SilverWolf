#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Opcode {
    Nop,
    Break,
    LoadNil,
    LoadB,
    LoadN,
    LoadK,
    Move,
    GetGlobal,
    SetGlobal,
    GetUpval,
    SetUpval,
    CloseUpvals,
    GetImport,
    GetTable,
    SetTable,
    GetTableKS,
    SetTableKS,
    GetTableN,
    SetTableN,
    NewClosure,
    NameCall,
    Call,
    Return,
    Jump,
    JumpBack,
    JumpIf,
    JumpIfNot,
    JumpIfEq,
    JumpIfLe,
    JumpIfLt,
    JumpIfNotEq,
    JumpIfNotLe,
    JumpIfNotLt,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    AddK,
    SubK,
    MulK,
    DivK,
    ModK,
    PowK,
    Band,
    Bor,
    BandK,
    BorK,
    And,
    Or,
    AndK,
    OrK,
    Concat,
    Not,
    Minus,
    Length,
    NewTable,
    DupTable,
    SetList,
    ForNPrep,
    ForNLoop,
    ForGLoop,
    ForGPrepInext,
    DepForGLoopInext,
    ForGPrepNext,
    NativeCall,
    GetVarargs,
    DupClosure,
    PrepVarargs,
    LoadKX,
    JumpX,
    FastCall,
    Coverage,
    Capture,
    DepJumpIfEqK,
    DepJumpIfNotEqK,
    FastCall1,
    FastCall2,
    FastCall2K,
    ForGPrep,
    JumpXEqKNil,
    JumpXEqKB,
    JumpXEqKN,
    JumpXEqKS,
    Idiv,
    IdivK,
    Unknown(u8),
}

/// The opcode of each opcode byte. The client moved the four bitwise opcodes in front of `AND`, so every stock
/// opcode from `AND` on sits four bytes later than in stock Luau.
const OPCODES: [Opcode; 87] = [
    Opcode::Nop,
    Opcode::Break,
    Opcode::LoadNil,
    Opcode::LoadB,
    Opcode::LoadN,
    Opcode::LoadK,
    Opcode::Move,
    Opcode::GetGlobal,
    Opcode::SetGlobal,
    Opcode::GetUpval,
    Opcode::SetUpval,
    Opcode::CloseUpvals,
    Opcode::GetImport,
    Opcode::GetTable,
    Opcode::SetTable,
    Opcode::GetTableKS,
    Opcode::SetTableKS,
    Opcode::GetTableN,
    Opcode::SetTableN,
    Opcode::NewClosure,
    Opcode::NameCall,
    Opcode::Call,
    Opcode::Return,
    Opcode::Jump,
    Opcode::JumpBack,
    Opcode::JumpIf,
    Opcode::JumpIfNot,
    Opcode::JumpIfEq,
    Opcode::JumpIfLe,
    Opcode::JumpIfLt,
    Opcode::JumpIfNotEq,
    Opcode::JumpIfNotLe,
    Opcode::JumpIfNotLt,
    Opcode::Add,
    Opcode::Sub,
    Opcode::Mul,
    Opcode::Div,
    Opcode::Mod,
    Opcode::Pow,
    Opcode::AddK,
    Opcode::SubK,
    Opcode::MulK,
    Opcode::DivK,
    Opcode::ModK,
    Opcode::PowK,
    Opcode::Band,
    Opcode::Bor,
    Opcode::BandK,
    Opcode::BorK,
    Opcode::And,
    Opcode::Or,
    Opcode::AndK,
    Opcode::OrK,
    Opcode::Concat,
    Opcode::Not,
    Opcode::Minus,
    Opcode::Length,
    Opcode::NewTable,
    Opcode::DupTable,
    Opcode::SetList,
    Opcode::ForNPrep,
    Opcode::ForNLoop,
    Opcode::ForGLoop,
    Opcode::ForGPrepInext,
    Opcode::DepForGLoopInext,
    Opcode::ForGPrepNext,
    Opcode::NativeCall,
    Opcode::GetVarargs,
    Opcode::DupClosure,
    Opcode::PrepVarargs,
    Opcode::LoadKX,
    Opcode::JumpX,
    Opcode::FastCall,
    Opcode::Coverage,
    Opcode::Capture,
    Opcode::DepJumpIfEqK,
    Opcode::DepJumpIfNotEqK,
    Opcode::FastCall1,
    Opcode::FastCall2,
    Opcode::FastCall2K,
    Opcode::ForGPrep,
    Opcode::JumpXEqKNil,
    Opcode::JumpXEqKB,
    Opcode::JumpXEqKN,
    Opcode::JumpXEqKS,
    Opcode::Idiv,
    Opcode::IdivK,
];

impl Opcode {
    pub fn from_byte(byte: u8) -> Opcode {
        OPCODES.get(usize::from(byte)).copied().unwrap_or(Opcode::Unknown(byte))
    }

    pub fn has_aux_word(self) -> bool {
        matches!(
            self,
            Opcode::GetGlobal
                | Opcode::SetGlobal
                | Opcode::GetImport
                | Opcode::GetTableKS
                | Opcode::SetTableKS
                | Opcode::NameCall
                | Opcode::NewTable
                | Opcode::SetList
                | Opcode::ForGLoop
                | Opcode::LoadKX
                | Opcode::FastCall2
                | Opcode::FastCall2K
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
                | Opcode::DepJumpIfEqK
                | Opcode::DepJumpIfNotEqK
        )
    }

    pub fn mnemonic(self) -> &'static str {
        match self {
            Opcode::Nop => "NOP",
            Opcode::Break => "BREAK",
            Opcode::LoadNil => "LOADNIL",
            Opcode::LoadB => "LOADB",
            Opcode::LoadN => "LOADN",
            Opcode::LoadK => "LOADK",
            Opcode::Move => "MOVE",
            Opcode::GetGlobal => "GETGLOBAL",
            Opcode::SetGlobal => "SETGLOBAL",
            Opcode::GetUpval => "GETUPVAL",
            Opcode::SetUpval => "SETUPVAL",
            Opcode::CloseUpvals => "CLOSEUPVALS",
            Opcode::GetImport => "GETIMPORT",
            Opcode::GetTable => "GETTABLE",
            Opcode::SetTable => "SETTABLE",
            Opcode::GetTableKS => "GETTABLEKS",
            Opcode::SetTableKS => "SETTABLEKS",
            Opcode::GetTableN => "GETTABLEN",
            Opcode::SetTableN => "SETTABLEN",
            Opcode::NewClosure => "NEWCLOSURE",
            Opcode::NameCall => "NAMECALL",
            Opcode::Call => "CALL",
            Opcode::Return => "RETURN",
            Opcode::Jump => "JUMP",
            Opcode::JumpBack => "JUMPBACK",
            Opcode::JumpIf => "JUMPIF",
            Opcode::JumpIfNot => "JUMPIFNOT",
            Opcode::JumpIfEq => "JUMPIFEQ",
            Opcode::JumpIfLe => "JUMPIFLE",
            Opcode::JumpIfLt => "JUMPIFLT",
            Opcode::JumpIfNotEq => "JUMPIFNOTEQ",
            Opcode::JumpIfNotLe => "JUMPIFNOTLE",
            Opcode::JumpIfNotLt => "JUMPIFNOTLT",
            Opcode::Add => "ADD",
            Opcode::Sub => "SUB",
            Opcode::Mul => "MUL",
            Opcode::Div => "DIV",
            Opcode::Mod => "MOD",
            Opcode::Pow => "POW",
            Opcode::AddK => "ADDK",
            Opcode::SubK => "SUBK",
            Opcode::MulK => "MULK",
            Opcode::DivK => "DIVK",
            Opcode::ModK => "MODK",
            Opcode::PowK => "POWK",
            Opcode::Band => "BAND",
            Opcode::Bor => "BOR",
            Opcode::BandK => "BANDK",
            Opcode::BorK => "BORK",
            Opcode::And => "AND",
            Opcode::Or => "OR",
            Opcode::AndK => "ANDK",
            Opcode::OrK => "ORK",
            Opcode::Concat => "CONCAT",
            Opcode::Not => "NOT",
            Opcode::Minus => "MINUS",
            Opcode::Length => "LENGTH",
            Opcode::NewTable => "NEWTABLE",
            Opcode::DupTable => "DUPTABLE",
            Opcode::SetList => "SETLIST",
            Opcode::ForNPrep => "FORNPREP",
            Opcode::ForNLoop => "FORNLOOP",
            Opcode::ForGLoop => "FORGLOOP",
            Opcode::ForGPrepInext => "FORGPREP_INEXT",
            Opcode::DepForGLoopInext => "FORGLOOP_INEXT",
            Opcode::ForGPrepNext => "FORGPREP_NEXT",
            Opcode::NativeCall => "NATIVECALL",
            Opcode::GetVarargs => "GETVARARGS",
            Opcode::DupClosure => "DUPCLOSURE",
            Opcode::PrepVarargs => "PREPVARARGS",
            Opcode::LoadKX => "LOADKX",
            Opcode::JumpX => "JUMPX",
            Opcode::FastCall => "FASTCALL",
            Opcode::Coverage => "COVERAGE",
            Opcode::Capture => "CAPTURE",
            Opcode::DepJumpIfEqK => "JUMPIFEQK",
            Opcode::DepJumpIfNotEqK => "JUMPIFNOTEQK",
            Opcode::FastCall1 => "FASTCALL1",
            Opcode::FastCall2 => "FASTCALL2",
            Opcode::FastCall2K => "FASTCALL2K",
            Opcode::ForGPrep => "FORGPREP",
            Opcode::JumpXEqKNil => "JUMPXEQKNIL",
            Opcode::JumpXEqKB => "JUMPXEQKB",
            Opcode::JumpXEqKN => "JUMPXEQKN",
            Opcode::JumpXEqKS => "JUMPXEQKS",
            Opcode::Idiv => "IDIV",
            Opcode::IdivK => "IDIVK",
            Opcode::Unknown(_) => "UNKNOWN",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Instruction {
    pub pc: usize,
    pub opcode: Opcode,
    pub word: u32,
    pub aux: u32,
}

impl Instruction {
    pub fn a(&self) -> u8 {
        (self.word >> 8) as u8
    }

    pub fn b(&self) -> u8 {
        (self.word >> 16) as u8
    }

    pub fn c(&self) -> u8 {
        (self.word >> 24) as u8
    }

    pub fn d(&self) -> i32 {
        (self.word as i32) >> 16
    }

    pub fn e(&self) -> i32 {
        (self.word as i32) >> 8
    }

    pub fn jump_target(&self) -> usize {
        (self.pc as i64 + 1 + i64::from(self.d())) as usize
    }

    pub fn long_jump_target(&self) -> usize {
        (self.pc as i64 + 1 + i64::from(self.e())) as usize
    }

    pub fn skip_target(&self) -> usize {
        self.pc + 1 + usize::from(self.c())
    }

    pub fn branch_target(&self) -> usize {
        if self.opcode == Opcode::JumpX {
            return self.long_jump_target();
        }

        self.jump_target()
    }
}

pub fn decode(code: &[u32]) -> Vec<Instruction> {
    let mut instructions = Vec::new();
    let mut pc = 0;

    while pc < code.len() {
        let word = code[pc];
        let opcode = Opcode::from_byte(word as u8);
        let length = if opcode.has_aux_word() { 2 } else { 1 };
        let aux = if length == 2 {
            code.get(pc + 1).copied().unwrap_or(0)
        } else {
            0
        };

        instructions.push(Instruction { pc, opcode, word, aux });
        pc += length;
    }

    instructions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bitwise_opcodes_sit_before_and() {
        assert_eq!(Opcode::from_byte(44), Opcode::PowK);
        assert_eq!(Opcode::from_byte(45), Opcode::Band);
        assert_eq!(Opcode::from_byte(49), Opcode::And);
        assert_eq!(Opcode::from_byte(84), Opcode::JumpXEqKS);
        assert_eq!(Opcode::from_byte(86), Opcode::IdivK);
        assert_eq!(Opcode::from_byte(87), Opcode::Unknown(87));
    }

    #[test]
    fn an_aux_word_belongs_to_its_instruction() {
        let get_global = 7 | (3 << 8);
        let instructions = decode(&[get_global, 42, 0]);

        assert_eq!(instructions.len(), 2);
        assert_eq!(instructions[0].aux, 42);
        assert_eq!(instructions[0].a(), 3);
        assert_eq!(instructions[1].pc, 2);
    }

    #[test]
    fn a_jump_back_lands_before_itself() {
        let jump_back = 24 | ((-3i32 as u32) << 16);
        let instruction = decode(&[0, 0, 0, jump_back])[3];

        assert_eq!(instruction.jump_target(), 1);
    }
}
