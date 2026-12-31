//! Left-to-right text composition and literal-array joins.

use super::super::shell;
use super::{Emitter, Kind, Value};
use crate::{
    declaration::single_quoted,
    expression::{Expression, TemplatePart},
};
use std::{collections::BTreeSet, fmt::Write as _};

impl Emitter<'_> {
    pub(super) fn join(
        &mut self,
        receiver: &Expression,
        arguments: &[Expression],
        depth: usize,
    ) -> Option<Value> {
        let Expression::Array(items) = receiver else {
            return None;
        };
        let [Expression::Text(separator)] = arguments else {
            return None;
        };
        let values = items
            .iter()
            .map(|item| self.expression(item, depth))
            .collect::<Option<Vec<_>>>()?;
        self.combine(&values, separator)
    }

    pub(super) fn template(&mut self, parts: &[TemplatePart], depth: usize) -> Option<Value> {
        let values = parts
            .iter()
            .map(|part| match part {
                TemplatePart::Text(text) => self.literal(text, Kind::Text),
                TemplatePart::Expression(expr) => self.expression(expr, depth),
                TemplatePart::Command(command) => self.echo_substitution(command),
                TemplatePart::Name(_) => None,
            })
            .collect::<Option<Vec<_>>>()?;
        self.combine(&values, "")
    }

    fn echo_substitution(&mut self, command: &str) -> Option<Value> {
        let args = shell::echo(command, &BTreeSet::new())?;
        let init = self.slot(Kind::Text)?;
        Some(Value {
            code: format!("{}; {}=\"$(builtin echo {args})\"", init.code, init.slot),
            ..init
        })
    }

    fn combine(&mut self, values: &[Value], separator: &str) -> Option<Value> {
        if separator.chars().any(char::is_control) {
            return None;
        }
        let init = self.slot(Kind::Text)?;
        let mut code = init.code.clone();
        let separator = single_quoted(separator);
        for (index, value) in values.iter().enumerate() {
            code.push_str("; ");
            code.push_str(&value.code);
            let between = if index == 0 { "''" } else { &separator };
            write!(
                code,
                "; {}=\"${{{}}}\"{between}\"${{{}}}\"",
                init.slot, init.slot, value.slot
            )
            .ok()?;
        }
        Some(Value { code, ..init })
    }
}
