//! Evaluate supported scalar expressions into reserved plain Bash variables,
//! preserving evaluation order and lazy control flow.

mod calls;
mod composite;

use std::collections::BTreeMap;

use super::{FAIL, function::Function};
use crate::{
    declaration::single_quoted,
    expression::{Expression, Operator},
    portable_record_projection::increment::{self, Scope},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Text,
    Number,
    Boolean,
}

impl Kind {
    pub(super) fn from_type(ty: &str) -> Option<Self> {
        match ty {
            "string" => Some(Self::Text),
            "number" | "integer" => Some(Self::Number),
            "boolean" => Some(Self::Boolean),
            _ => None,
        }
    }
}

pub(super) struct Value {
    pub(super) code: String,
    pub(super) slot: String,
    pub(super) kind: Kind,
}

pub(super) struct Emitter<'funcs> {
    functions: &'funcs BTreeMap<String, Function>,
    next: usize,
    calls: usize,
}

impl<'funcs> Emitter<'funcs> {
    pub(super) const fn new(functions: &'funcs BTreeMap<String, Function>, next: usize) -> Self {
        Self {
            functions,
            next,
            calls: 0,
        }
    }

    pub(super) const fn next_slot(&self) -> usize {
        self.next
    }
    pub(super) const fn calls(&self) -> usize {
        self.calls
    }

    pub(super) fn expression(&mut self, expr: &Expression, depth: usize) -> Option<Value> {
        if depth >= 32 {
            return None;
        }
        match expr {
            Expression::Text(text) => self.literal(text, Kind::Text),
            Expression::Number(number) if canonical(number) => self.literal(number, Kind::Number),
            Expression::Boolean(flag) => {
                self.literal(if *flag { "true" } else { "false" }, Kind::Boolean)
            }
            Expression::FunctionCall { name, arguments } => self.call(name, arguments, depth + 1),
            Expression::Binary {
                operator,
                left,
                right,
            } => self.binary(*operator, (left, right), depth + 1),
            Expression::Not(inner) => self.negate(inner, depth + 1),
            Expression::Conditional {
                condition,
                then,
                otherwise,
            } => self.conditional((condition, then, otherwise), depth + 1),
            Expression::Call {
                receiver,
                method,
                arguments,
            } if method == "join" => self.join(receiver, arguments, depth + 1),
            Expression::Template(parts) => self.template(parts, depth + 1),
            Expression::Number(_)
            | Expression::Null
            | Expression::Array(_)
            | Expression::Record(_)
            | Expression::Name(_)
            | Expression::Member { .. }
            | Expression::Index { .. }
            | Expression::Optional(_)
            | Expression::Call { .. }
            | Expression::Arrow { .. }
            | Expression::Negate(_)
            | Expression::TypeOf(_) => None,
        }
    }

    fn slot(&mut self, kind: Kind) -> Option<Value> {
        if self.next >= 256 {
            return None;
        }
        self.next += 1;
        let slot = format!("_lsh_portable_json_call_{}", self.next);
        let code = format!(
            "case \"$(builtin declare -p {slot} 2>/dev/null || :)\" in ('') ;; (*) {FAIL};; esac; builtin declare {slot}='' || builtin exit 2"
        );
        Some(Value { code, slot, kind })
    }

    fn literal(&mut self, text: &str, kind: Kind) -> Option<Value> {
        if text.chars().any(char::is_control) {
            return None;
        }
        let init = self.slot(kind)?;
        let code = format!("{}; {}={}", init.code, init.slot, single_quoted(text));
        Some(Value { code, ..init })
    }

    fn binary(
        &mut self,
        operator: Operator,
        (left, right): (&Expression, &Expression),
        depth: usize,
    ) -> Option<Value> {
        if matches!(operator, Operator::And | Operator::Or) {
            return self.logical(operator, (left, right), depth);
        }
        if operator != Operator::Add {
            return None;
        }
        let lhs = self.expression(left, depth)?;
        let rhs = self.expression(right, depth)?;
        if lhs.kind == Kind::Text && rhs.kind == Kind::Text {
            let init = self.slot(Kind::Text)?;
            return Some(Value {
                code: format!(
                    "{}; {}; {}; {}=\"${{{}}}${{{}}}\"",
                    lhs.code, rhs.code, init.code, init.slot, lhs.slot, rhs.slot
                ),
                ..init
            });
        }
        if lhs.kind != Kind::Number
            || rhs.kind != Kind::Number
            || *right != Expression::Number("1".to_owned())
        {
            return None;
        }
        let init = self.slot(Kind::Number)?;
        Some(Value {
            code: format!(
                "{}; {}; {}; {}=\"${{{}}}\"; {}",
                lhs.code,
                rhs.code,
                init.code,
                init.slot,
                lhs.slot,
                increment::successor(&init.slot, Scope::ExistingWithGlobalScratch)
            ),
            ..init
        })
    }

    fn logical(
        &mut self,
        operator: Operator,
        (left, right): (&Expression, &Expression),
        depth: usize,
    ) -> Option<Value> {
        let lhs = self.expression(left, depth)?;
        let rhs = self.expression(right, depth)?;
        if lhs.kind != Kind::Boolean || rhs.kind != Kind::Boolean {
            return None;
        }
        let init = self.slot(Kind::Boolean)?;
        let condition = if operator == Operator::And {
            "true"
        } else {
            "false"
        };
        Some(Value {
            code: format!(
                "{}; {}; if builtin test \"${{{}}}\" = {condition}; then {}; {}=\"${{{}}}\"; else {}=\"${{{}}}\"; fi",
                lhs.code, init.code, lhs.slot, rhs.code, init.slot, rhs.slot, init.slot, lhs.slot
            ),
            ..init
        })
    }

    fn negate(&mut self, inner: &Expression, depth: usize) -> Option<Value> {
        let value = self.expression(inner, depth)?;
        if value.kind != Kind::Boolean {
            return None;
        }
        let init = self.slot(Kind::Boolean)?;
        Some(Value {
            code: format!(
                "{}; {}; if builtin test \"${{{}}}\" = true; then {}=false; else {}=true; fi",
                value.code, init.code, value.slot, init.slot, init.slot
            ),
            ..init
        })
    }

    fn conditional(
        &mut self,
        (condition, then, otherwise): (&Expression, &Expression, &Expression),
        depth: usize,
    ) -> Option<Value> {
        let cond = self.expression(condition, depth)?;
        let yes = self.expression(then, depth)?;
        let no = self.expression(otherwise, depth)?;
        if cond.kind != Kind::Boolean || yes.kind != no.kind {
            return None;
        }
        let init = self.slot(yes.kind)?;
        Some(Value {
            code: format!(
                "{}; {}; if builtin test \"${{{}}}\" = true; then {}; {}=\"${{{}}}\"; else {}; {}=\"${{{}}}\"; fi",
                cond.code,
                init.code,
                cond.slot,
                yes.code,
                init.slot,
                yes.slot,
                no.code,
                init.slot,
                no.slot
            ),
            ..init
        })
    }
}

fn canonical(number: &str) -> bool {
    number
        .parse::<u64>()
        .is_ok_and(|value| value < 1_000_000_000_000_000_000 && value.to_string() == number)
}
