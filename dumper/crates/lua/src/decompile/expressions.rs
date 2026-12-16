use crate::syntax::{BinaryOperator, Expression, TableItem, UnaryOperator};

pub fn negate(expression: Expression) -> Expression {
    match expression {
        Expression::Unary(UnaryOperator::Not, operand) => *operand,
        Expression::Binary(operator, left, right) => match operator.negated_comparison() {
            Some(negated) => Expression::Binary(negated, left, right),
            None => Expression::unary(UnaryOperator::Not, Expression::Binary(operator, left, right)),
        },
        other => Expression::unary(UnaryOperator::Not, other),
    }
}

pub fn conditional_value(condition: Expression, when_true: Expression, when_false: Expression) -> Expression {
    if when_true == when_false {
        return when_true;
    }

    if when_true == condition {
        return Expression::binary(BinaryOperator::Or, condition, when_false);
    }

    if when_false == condition {
        return Expression::binary(BinaryOperator::And, condition, when_true);
    }

    let Expression::Unary(UnaryOperator::Not, operand) = condition else {
        return if_else(condition, when_true, when_false);
    };
    let operand = *operand;

    if when_false == operand {
        return Expression::binary(BinaryOperator::Or, operand, when_true);
    }

    if when_true == operand {
        return Expression::binary(BinaryOperator::And, operand, when_false);
    }

    if_else(operand, when_false, when_true)
}

pub fn short_circuit(condition: Expression, when_true: Expression, when_false: Expression) -> Expression {
    match (&when_true, &when_false) {
        (Expression::Boolean(true), _) => or(condition, when_false),
        (Expression::Boolean(false), _) => and(negate(condition), when_false),
        (_, Expression::Boolean(true)) => or(negate(condition), when_true),
        (_, Expression::Boolean(false)) => and(condition, when_true),
        _ => if_else(condition, when_true, when_false),
    }
}

fn or(left: Expression, right: Expression) -> Expression {
    match (&left, &right) {
        (Expression::Boolean(true), _) | (_, Expression::Boolean(true)) => Expression::Boolean(true),
        (Expression::Boolean(false), _) => right,
        (_, Expression::Boolean(false)) => left,
        _ => Expression::binary(BinaryOperator::Or, left, right),
    }
}

fn and(left: Expression, right: Expression) -> Expression {
    match (&left, &right) {
        (Expression::Boolean(false), _) | (_, Expression::Boolean(false)) => Expression::Boolean(false),
        (Expression::Boolean(true), _) => right,
        (_, Expression::Boolean(true)) => left,
        _ => Expression::binary(BinaryOperator::And, left, right),
    }
}

fn if_else(condition: Expression, when_true: Expression, when_false: Expression) -> Expression {
    Expression::IfElse(Box::new(condition), Box::new(when_true), Box::new(when_false))
}

pub fn iterator_list(generator: Expression, state: Expression, control: Expression) -> Vec<Expression> {
    let mut iterators = vec![generator];

    if state != Expression::Nil {
        iterators.push(state);
    }

    if control != Expression::Nil {
        iterators.push(control);
    }

    iterators
}

pub fn has_call(expression: &Expression) -> bool {
    any_part(expression, &|part| {
        matches!(part, Expression::Call(..) | Expression::MethodCall(..))
    })
}

pub fn contains(expression: &Expression, needle: &Expression) -> bool {
    any_part(expression, &|part| part == needle)
}

pub fn mentions_loop_variable(expression: &Expression) -> bool {
    any_part(expression, &|part| match part {
        Expression::Name(name) => is_loop_variable(name),
        _ => false,
    })
}

fn is_loop_variable(name: &str) -> bool {
    let Some(digits) = name.strip_prefix('i').or_else(|| name.strip_prefix('k')) else {
        return false;
    };

    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
}

fn any_part(expression: &Expression, matches: &dyn Fn(&Expression) -> bool) -> bool {
    if matches(expression) {
        return true;
    }

    match expression {
        Expression::Index(object, key) => any_part(object, matches) || any_part(key, matches),
        Expression::Binary(_, left, right) => any_part(left, matches) || any_part(right, matches),
        Expression::Field(object, _) => any_part(object, matches),
        Expression::Unary(_, operand) => any_part(operand, matches),
        Expression::IfElse(condition, when_true, when_false) => {
            any_part(condition, matches) || any_part(when_true, matches) || any_part(when_false, matches)
        }
        Expression::Call(function, arguments) => {
            any_part(function, matches) || arguments.iter().any(|argument| any_part(argument, matches))
        }
        Expression::MethodCall(object, _, arguments) => {
            any_part(object, matches) || arguments.iter().any(|argument| any_part(argument, matches))
        }
        Expression::Table(items) => items.iter().any(|item| item_has_part(item, matches)),
        _ => false,
    }
}

fn item_has_part(item: &TableItem, matches: &dyn Fn(&Expression) -> bool) -> bool {
    match item {
        TableItem::Positional(value) | TableItem::Named(_, value) => any_part(value, matches),
        TableItem::Keyed(key, value) => any_part(key, matches) || any_part(value, matches),
    }
}
