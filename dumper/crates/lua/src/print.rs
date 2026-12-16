use crate::syntax::{Block, DecompiledFunction, Expression, Statement, TableItem, UNARY_PRECEDENCE, is_identifier};

pub struct SourcePrinter<'a> {
    functions: &'a [DecompiledFunction],
    source: String,
    depth: usize,
}

impl<'a> SourcePrinter<'a> {
    pub fn new(functions: &'a [DecompiledFunction]) -> Self {
        Self {
            functions,
            source: String::new(),
            depth: 0,
        }
    }

    pub fn print_chunk(mut self, main_function: usize) -> String {
        if let Some(main) = self.functions.get(main_function) {
            self.block(&main.body);
        }

        self.source
    }

    fn indent(&mut self) {
        for _ in 0..self.depth {
            self.source.push('\t');
        }
    }

    fn block(&mut self, block: &Block) {
        for statement in block {
            self.statement(statement);
        }
    }

    fn nested_block(&mut self, block: &Block) {
        self.depth += 1;
        self.block(block);
        self.depth -= 1;
    }

    fn line(&mut self, text: &str) {
        self.indent();
        self.source.push_str(text);
        self.source.push('\n');
    }

    fn statement(&mut self, statement: &Statement) {
        match statement {
            Statement::Comment(text) => {
                for line in text.split('\n') {
                    self.line(&format!("-- {line}"));
                }
            }
            Statement::Local(names, values) => self.local(names, values),
            Statement::Assign(targets, values) => self.assignment(targets, values),
            Statement::Call(call) => {
                self.indent();
                self.expression(call, 0);
                self.source.push('\n');
            }
            Statement::While(condition, body) => {
                self.indent();
                self.source.push_str("while ");
                self.expression(condition, 0);
                self.source.push_str(" do\n");
                self.nested_block(body);
                self.line("end");
            }
            Statement::Repeat(body, condition) => {
                self.line("repeat");
                self.nested_block(body);
                self.indent();
                self.source.push_str("until ");
                self.expression(condition, 0);
                self.source.push('\n');
            }
            Statement::NumericFor {
                variable,
                start,
                stop,
                step,
                body,
            } => {
                self.indent();
                self.source.push_str(&format!("for {variable} = "));
                self.expression(start, 0);
                self.source.push_str(", ");
                self.expression(stop, 0);

                if let Some(step) = step {
                    self.source.push_str(", ");
                    self.expression(step, 0);
                }

                self.source.push_str(" do\n");
                self.nested_block(body);
                self.line("end");
            }
            Statement::GenericFor {
                variables,
                iterators,
                body,
            } => {
                self.indent();
                self.source.push_str(&format!("for {} in ", variables.join(", ")));
                self.expression_list(iterators);
                self.source.push_str(" do\n");
                self.nested_block(body);
                self.line("end");
            }
            Statement::If {
                condition,
                then_block,
                else_block,
            } => self.if_statement(condition, then_block, else_block.as_ref()),
            Statement::Return(values) => {
                self.indent();
                self.source.push_str("return");

                if !values.is_empty() {
                    self.source.push(' ');
                    self.expression_list(values);
                }

                self.source.push('\n');
            }
            Statement::Break => self.line("break"),
            Statement::Continue => self.line("continue"),
        }
    }

    fn local(&mut self, names: &[String], values: &[Expression]) {
        if let ([name], [Expression::Closure(function)]) = (names, values) {
            self.indent();
            self.source.push_str(&format!("local function {name}"));
            self.function_body(*function, false);
            self.source.push('\n');
            return;
        }

        self.indent();
        self.source.push_str("local ");
        self.source.push_str(&names.join(", "));

        if !values.is_empty() {
            self.source.push_str(" = ");
            self.expression_list(values);
        }

        self.source.push('\n');
    }

    fn assignment(&mut self, targets: &[Expression], values: &[Expression]) {
        if let ([target], [Expression::Closure(function)]) = (targets, values) {
            self.function_declaration(target, *function);
            return;
        }

        self.indent();
        self.expression_list(targets);
        self.source.push_str(" = ");
        self.expression_list(values);
        self.source.push('\n');
    }

    fn function_declaration(&mut self, target: &Expression, function: usize) {
        let name = self.expression_text(target);
        let is_method = self
            .functions
            .get(function)
            .is_some_and(|decompiled| decompiled.parameters.first().is_some_and(|first| first == "self"));

        self.indent();
        self.source.push_str("function ");

        match name.rfind('.').filter(|_| is_method) {
            Some(dot) => {
                self.source.push_str(&format!("{}:{}", &name[..dot], &name[dot + 1..]));
                self.function_body(function, true);
            }
            None => {
                self.source.push_str(&name);
                self.function_body(function, false);
            }
        }

        self.source.push('\n');
    }

    fn if_statement(&mut self, condition: &Expression, then_block: &Block, else_block: Option<&Block>) {
        self.indent();
        self.source.push_str("if ");
        self.expression(condition, 0);
        self.source.push_str(" then\n");
        self.nested_block(then_block);

        if let Some(else_block) = else_block {
            self.line("else");
            self.nested_block(else_block);
        }

        self.line("end");
    }

    fn function_body(&mut self, function: usize, skips_self: bool) {
        let Some(decompiled) = self.functions.get(function) else {
            self.source.push_str("() --[[missing function]] end");
            return;
        };

        let skipped = usize::from(skips_self && !decompiled.parameters.is_empty());
        let mut parameters: Vec<&str> = decompiled.parameters[skipped..].iter().map(String::as_str).collect();
        if decompiled.is_vararg {
            parameters.push("...");
        }

        self.source.push_str(&format!("({})\n", parameters.join(", ")));
        self.depth += 1;

        if decompiled.is_partial {
            self.line("-- [decompiler: partial reconstruction below]");
        }

        self.block(&decompiled.body);
        self.depth -= 1;
        self.indent();
        self.source.push_str("end");
    }

    fn expression_list(&mut self, expressions: &[Expression]) {
        for (position, expression) in expressions.iter().enumerate() {
            if position > 0 {
                self.source.push_str(", ");
            }

            self.expression(expression, 0);
        }
    }

    fn expression_text(&self, expression: &Expression) -> String {
        let mut printer = SourcePrinter::new(self.functions);
        printer.expression(expression, 0);

        printer.source
    }

    fn expression(&mut self, expression: &Expression, parent_precedence: u8) {
        match expression {
            Expression::Nil => self.source.push_str("nil"),
            Expression::Boolean(value) => self.source.push_str(if *value { "true" } else { "false" }),
            Expression::Number(value) => self.source.push_str(&format_number(*value)),
            Expression::String(bytes) => self.source.push_str(&quote_string(bytes)),
            Expression::Vararg => self.source.push_str("..."),
            Expression::Name(name) => self.source.push_str(name),
            Expression::Upvalue(index) => self.source.push_str(&format!("upval{index}")),
            Expression::Raw(text) => self.source.push_str(text),
            Expression::Index(object, key) => {
                self.prefix_expression(object);
                self.source.push('[');
                self.expression(key, 0);
                self.source.push(']');
            }
            Expression::Field(object, name) => {
                self.prefix_expression(object);
                self.source.push('.');
                self.source.push_str(name);
            }
            Expression::Call(function, arguments) => {
                self.prefix_expression(function);
                self.arguments(arguments);
            }
            Expression::MethodCall(object, method, arguments) => {
                self.prefix_expression(object);
                self.source.push(':');
                self.source.push_str(method);
                self.arguments(arguments);
            }
            Expression::Table(items) => self.table(items),
            Expression::Closure(function) => {
                self.source.push_str("function");
                self.function_body(*function, false);
            }
            Expression::IfElse(condition, when_true, when_false) => {
                let needs_parentheses = parent_precedence > 0;
                self.open_parenthesis(needs_parentheses);
                self.source.push_str("if ");
                self.expression(condition, 0);
                self.source.push_str(" then ");
                self.expression(when_true, 0);
                self.source.push_str(" else ");
                self.expression(when_false, 0);
                self.close_parenthesis(needs_parentheses);
            }
            Expression::Unary(operator, operand) => {
                let needs_parentheses = UNARY_PRECEDENCE < parent_precedence;
                self.open_parenthesis(needs_parentheses);
                self.source.push_str(operator.symbol());
                self.expression(operand, UNARY_PRECEDENCE);
                self.close_parenthesis(needs_parentheses);
            }
            Expression::Binary(operator, left, right) => {
                let (left_precedence, right_precedence) = operator.precedence();
                let needs_parentheses = left_precedence < parent_precedence;
                self.open_parenthesis(needs_parentheses);
                self.expression(left, left_precedence);
                self.source.push_str(&format!(" {} ", operator.symbol()));
                self.expression(right, right_precedence + 1);
                self.close_parenthesis(needs_parentheses);
            }
        }
    }

    fn open_parenthesis(&mut self, is_needed: bool) {
        if is_needed {
            self.source.push('(');
        }
    }

    fn close_parenthesis(&mut self, is_needed: bool) {
        if is_needed {
            self.source.push(')');
        }
    }

    fn prefix_expression(&mut self, expression: &Expression) {
        let needs_parentheses = matches!(
            expression,
            Expression::Binary(..)
                | Expression::Unary(..)
                | Expression::Number(_)
                | Expression::Boolean(_)
                | Expression::Nil
                | Expression::String(_)
                | Expression::Table(_)
                | Expression::Closure(_)
                | Expression::IfElse(..)
                | Expression::Vararg
        );

        self.open_parenthesis(needs_parentheses);
        self.expression(expression, 0);
        self.close_parenthesis(needs_parentheses);
    }

    fn arguments(&mut self, arguments: &[Expression]) {
        self.source.push('(');
        self.expression_list(arguments);
        self.source.push(')');
    }

    fn table(&mut self, items: &[TableItem]) {
        self.source.push('{');

        for (position, item) in items.iter().enumerate() {
            if position > 0 {
                self.source.push_str(", ");
            }

            self.table_item(item);
        }

        self.source.push('}');
    }

    fn table_item(&mut self, item: &TableItem) {
        match item {
            TableItem::Positional(value) => self.expression(value, 0),
            TableItem::Named(name, value) => {
                let key = if is_identifier(name) {
                    name.clone()
                } else {
                    format!("[{}]", quote_string(name.as_bytes()))
                };
                self.source.push_str(&format!("{key} = "));
                self.expression(value, 0);
            }
            TableItem::Keyed(key, value) => {
                self.source.push('[');
                self.expression(key, 0);
                self.source.push_str("] = ");
                self.expression(value, 0);
            }
        }
    }
}

fn format_number(value: f64) -> String {
    if value.is_nan() {
        return "0/0".to_owned();
    }

    if value.is_infinite() {
        return if value < 0.0 { "-1/0" } else { "1/0" }.to_owned();
    }

    if value == value.trunc() && value.abs() < 1e15 {
        return format!("{}", value as i64);
    }

    let text = format!("{value}");
    if text.contains(['.', 'e', 'E']) {
        return text;
    }

    format!("{text}.0")
}

fn quote_string(bytes: &[u8]) -> String {
    let mut quoted = String::with_capacity(bytes.len() + 2);
    quoted.push('"');

    for &byte in bytes {
        match byte {
            b'"' => quoted.push_str("\\\""),
            b'\\' => quoted.push_str("\\\\"),
            b'\n' => quoted.push_str("\\n"),
            b'\r' => quoted.push_str("\\r"),
            b'\t' => quoted.push_str("\\t"),
            0 => quoted.push_str("\\0"),
            0x20..=0x7e => quoted.push(char::from(byte)),
            _ => quoted.push_str(&format!("\\{byte}")),
        }
    }

    quoted.push('"');

    quoted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_back_as_lua() {
        assert_eq!(format_number(3.0), "3");
        assert_eq!(format_number(-0.5), "-0.5");
        assert_eq!(format_number(f64::INFINITY), "1/0");
        assert_eq!(format_number(f64::NAN), "0/0");
        assert_eq!(format_number(1e20), "100000000000000000000.0");
    }

    #[test]
    fn strings_escape_what_lua_needs() {
        assert_eq!(quote_string(b"a\"b\n"), "\"a\\\"b\\n\"");
        assert_eq!(quote_string(&[0xe4]), "\"\\228\"");
    }
}
