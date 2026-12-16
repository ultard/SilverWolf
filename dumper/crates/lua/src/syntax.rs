#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BinaryOperator {
    Add,
    Subtract,
    Multiply,
    Divide,
    FloorDivide,
    Modulo,
    Power,
    Concatenate,
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    And,
    Or,
    BitwiseAnd,
    BitwiseOr,
}

impl BinaryOperator {
    pub fn symbol(self) -> &'static str {
        match self {
            BinaryOperator::Add => "+",
            BinaryOperator::Subtract => "-",
            BinaryOperator::Multiply => "*",
            BinaryOperator::Divide => "/",
            BinaryOperator::FloorDivide => "//",
            BinaryOperator::Modulo => "%",
            BinaryOperator::Power => "^",
            BinaryOperator::Concatenate => "..",
            BinaryOperator::Equal => "==",
            BinaryOperator::NotEqual => "~=",
            BinaryOperator::Less => "<",
            BinaryOperator::LessOrEqual => "<=",
            BinaryOperator::Greater => ">",
            BinaryOperator::GreaterOrEqual => ">=",
            BinaryOperator::And => "and",
            BinaryOperator::Or => "or",
            BinaryOperator::BitwiseAnd => "&",
            BinaryOperator::BitwiseOr => "|",
        }
    }

    pub fn precedence(self) -> (u8, u8) {
        match self {
            BinaryOperator::Or => (1, 1),
            BinaryOperator::And => (2, 2),
            BinaryOperator::Equal
            | BinaryOperator::NotEqual
            | BinaryOperator::Less
            | BinaryOperator::LessOrEqual
            | BinaryOperator::Greater
            | BinaryOperator::GreaterOrEqual => (3, 3),
            BinaryOperator::BitwiseOr => (4, 4),
            BinaryOperator::BitwiseAnd => (5, 5),
            BinaryOperator::Concatenate => (9, 8),
            BinaryOperator::Add | BinaryOperator::Subtract => (10, 10),
            BinaryOperator::Multiply
            | BinaryOperator::Divide
            | BinaryOperator::FloorDivide
            | BinaryOperator::Modulo => (11, 11),
            BinaryOperator::Power => (14, 13),
        }
    }

    pub fn negated_comparison(self) -> Option<BinaryOperator> {
        match self {
            BinaryOperator::Equal => Some(BinaryOperator::NotEqual),
            BinaryOperator::NotEqual => Some(BinaryOperator::Equal),
            BinaryOperator::Less => Some(BinaryOperator::GreaterOrEqual),
            BinaryOperator::LessOrEqual => Some(BinaryOperator::Greater),
            BinaryOperator::Greater => Some(BinaryOperator::LessOrEqual),
            BinaryOperator::GreaterOrEqual => Some(BinaryOperator::Less),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UnaryOperator {
    Negate,
    Not,
    Length,
}

impl UnaryOperator {
    pub fn symbol(self) -> &'static str {
        match self {
            UnaryOperator::Negate => "-",
            UnaryOperator::Not => "not ",
            UnaryOperator::Length => "#",
        }
    }
}

pub const UNARY_PRECEDENCE: u8 = 12;

#[derive(Clone, Debug, PartialEq)]
pub enum Expression {
    Nil,
    Boolean(bool),
    Number(f64),
    String(Vec<u8>),
    Vararg,
    Name(String),
    Upvalue(usize),
    Index(Box<Expression>, Box<Expression>),
    Field(Box<Expression>, String),
    Call(Box<Expression>, Vec<Expression>),
    MethodCall(Box<Expression>, String, Vec<Expression>),
    Table(Vec<TableItem>),
    Binary(BinaryOperator, Box<Expression>, Box<Expression>),
    Unary(UnaryOperator, Box<Expression>),
    Closure(usize),
    IfElse(Box<Expression>, Box<Expression>, Box<Expression>),
    Raw(String),
}

impl Expression {
    pub fn binary(operator: BinaryOperator, left: Expression, right: Expression) -> Expression {
        Expression::Binary(operator, Box::new(left), Box::new(right))
    }

    pub fn unary(operator: UnaryOperator, operand: Expression) -> Expression {
        Expression::Unary(operator, Box::new(operand))
    }

    pub fn index(object: Expression, key: Expression) -> Expression {
        Expression::Index(Box::new(object), Box::new(key))
    }

    pub fn member(object: Expression, key: &[u8]) -> Expression {
        match std::str::from_utf8(key) {
            Ok(name) if is_identifier(name) => Expression::Field(Box::new(object), name.to_owned()),
            _ => Expression::index(object, Expression::String(key.to_vec())),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TableItem {
    Positional(Expression),
    Keyed(Expression, Expression),
    Named(String, Expression),
}

pub type Block = Vec<Statement>;

#[derive(Clone, Debug)]
pub enum Statement {
    Local(Vec<String>, Vec<Expression>),
    Assign(Vec<Expression>, Vec<Expression>),
    Call(Expression),
    While(Expression, Block),
    Repeat(Block, Expression),
    NumericFor {
        variable: String,
        start: Expression,
        stop: Expression,
        step: Option<Expression>,
        body: Block,
    },
    GenericFor {
        variables: Vec<String>,
        iterators: Vec<Expression>,
        body: Block,
    },
    If {
        condition: Expression,
        then_block: Block,
        else_block: Option<Block>,
    },
    Return(Vec<Expression>),
    Break,
    Continue,
    Comment(String),
}

#[derive(Clone, Debug)]
pub struct DecompiledFunction {
    pub parameters: Vec<String>,
    pub is_vararg: bool,
    pub body: Block,
    pub is_partial: bool,
}

const KEYWORDS: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local", "nil", "not", "or",
    "repeat", "return", "then", "true", "until", "while", "continue",
];

pub fn is_identifier(text: &str) -> bool {
    let mut characters = text.chars();
    let starts_like_identifier = characters
        .next()
        .is_some_and(|first| first == '_' || first.is_ascii_alphabetic());

    starts_like_identifier
        && characters.all(|character| character == '_' || character.is_ascii_alphanumeric())
        && !KEYWORDS.contains(&text)
}
