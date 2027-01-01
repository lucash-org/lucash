//! Bounded evaluation of immutable, effect-free prefix values.

mod scope;

use std::collections::BTreeMap;

use crate::{
    expression::{Expression, Operator, TemplatePart},
    portable_constants::{self, Constant},
    portable_eval_methods,
};
use scope::Scope;

pub type Bindings = BTreeMap<String, Expression>;

/// The immutable name scope and shared evaluation budget.
pub struct Evaluation<'a> {
    names: &'a Scope<'a>,
    budget: &'a mut usize,
    depth: usize,
    checks: crate::portable::RuntimeChecks,
}

impl Evaluation<'_> {
    /// Evaluate an expression in the current scope.
    pub fn value(&mut self, expr: &Expression) -> Option<Expression> {
        evaluate_scope(expr, self.names, self.budget, (self.depth, self.checks))
    }

    /// Whether the explicit erasure mode is active.
    pub const fn erased(&self) -> bool {
        self.checks.erased()
    }

    /// Evaluate an arrow body in a fresh scope without resetting the budget.
    pub fn arrow(
        &mut self,
        body: &Expression,
        parameters: &[String],
        values: &[Expression],
    ) -> Option<Expression> {
        let entries = parameters
            .iter()
            .zip(values)
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect::<Vec<_>>();
        let scope = Scope::Frame {
            parent: self.names,
            entries: &entries,
        };
        evaluate_scope(body, &scope, self.budget, (self.depth, self.checks))
    }
}

/// Evaluate a closed literal tree or a reference to an already evaluated
/// immutable prefix declaration. Budget is shared by nested lambda calls.
pub fn evaluate(
    expr: &Expression,
    names: &Bindings,
    budget: &mut usize,
    depth: usize,
) -> Option<Expression> {
    evaluate_mode(
        expr,
        names,
        budget,
        (depth, crate::portable::RuntimeChecks::Preserve),
    )
}

/// Evaluate under a specific portable mode, retaining the same bound.
pub fn evaluate_mode(
    expr: &Expression,
    names: &Bindings,
    budget: &mut usize,
    mode: (usize, crate::portable::RuntimeChecks),
) -> Option<Expression> {
    evaluate_scope(expr, &Scope::Root(names), budget, mode)
}

fn evaluate_scope(
    expr: &Expression,
    names: &Scope<'_>,
    budget: &mut usize,
    (depth, checks): (usize, crate::portable::RuntimeChecks),
) -> Option<Expression> {
    if depth >= 64 || *budget == 0 {
        return None;
    }
    *budget -= 1;
    let result = evaluate_inner(
        expr,
        &mut Evaluation {
            names,
            budget,
            depth: depth + 1,
            checks,
        },
    )?;
    let units = crate::portable_eval_size::size(&result)?.div_ceil(256);
    *budget = budget.checked_sub(units)?;
    Some(result)
}

fn evaluate_inner(expr: &Expression, ctx: &mut Evaluation<'_>) -> Option<Expression> {
    match expr {
        Expression::Name(name) => ctx.names.get(name).cloned(),
        Expression::Array(items) => sequence(items, ctx),
        Expression::Record(items) => record(items, ctx),
        Expression::Call {
            receiver,
            method,
            arguments,
        } => {
            let value = ctx.value(receiver)?;
            portable_eval_methods::call(value, method, arguments, ctx)
        }
        Expression::Index { object, index } => {
            let value = ctx.value(object)?;
            let key = ctx.value(index)?;
            index_value(value, key)
        }
        Expression::Member { object, key } => property(ctx.value(object)?, key),
        Expression::Text(_) | Expression::Number(_) | Expression::Boolean(_) | Expression::Null => {
            Some(expr.clone())
        }
        Expression::Arrow { .. } | Expression::Optional(_) | Expression::FunctionCall { .. } => {
            None
        }
        Expression::Not(_)
        | Expression::Negate(_)
        | Expression::TypeOf(_)
        | Expression::Binary { .. }
        | Expression::Conditional { .. }
        | Expression::Template(_) => operators(expr, ctx),
    }
}

fn sequence(items: &[Expression], ctx: &mut Evaluation<'_>) -> Option<Expression> {
    if items.len() > 1024 {
        return None;
    }
    items
        .iter()
        .map(|item| ctx.value(item))
        .collect::<Option<Vec<_>>>()
        .map(Expression::Array)
}

fn record(items: &[(String, Expression)], ctx: &mut Evaluation<'_>) -> Option<Expression> {
    if items.len() > 1024 {
        return None;
    }
    items
        .iter()
        .map(|(key, item)| Some((key.clone(), ctx.value(item)?)))
        .collect::<Option<Vec<_>>>()
        .map(Expression::Record)
}

fn operators(expr: &Expression, ctx: &mut Evaluation<'_>) -> Option<Expression> {
    match expr {
        Expression::Binary {
            operator,
            left,
            right,
        } => binary(*operator, left, right, ctx),
        Expression::Conditional {
            condition,
            then,
            otherwise,
        } => {
            let Expression::Boolean(flag) = ctx.value(condition)? else {
                return None;
            };
            ctx.value(if flag { then } else { otherwise })
        }
        Expression::Not(body) => scalar(&Expression::Not(Box::new(ctx.value(body)?))),
        Expression::Negate(body) => scalar(&Expression::Negate(Box::new(ctx.value(body)?))),
        Expression::TypeOf(body) => type_of(ctx.value(body)?),
        Expression::Template(parts) => template(parts, ctx),
        Expression::Text(_)
        | Expression::Number(_)
        | Expression::Boolean(_)
        | Expression::Null
        | Expression::Array(_)
        | Expression::Record(_)
        | Expression::Name(_)
        | Expression::Member { .. }
        | Expression::Index { .. }
        | Expression::Optional(_)
        | Expression::Call { .. }
        | Expression::FunctionCall { .. }
        | Expression::Arrow { .. } => None,
    }
}

fn type_of(value: Expression) -> Option<Expression> {
    if matches!(value, Expression::Array(_) | Expression::Record(_)) {
        Some(Expression::Text("object".to_owned()))
    } else {
        scalar(&Expression::TypeOf(Box::new(value)))
    }
}

fn binary(
    op: Operator,
    left: &Expression,
    right: &Expression,
    ctx: &mut Evaluation<'_>,
) -> Option<Expression> {
    let value = ctx.value(left)?;
    match (op, &value) {
        (Operator::Coalesce, Expression::Null) => return ctx.value(right),
        (Operator::Coalesce, _) => return Some(value),
        (Operator::And, Expression::Boolean(false)) | (Operator::Or, Expression::Boolean(true)) => {
            return Some(value);
        }
        _ => {}
    }
    scalar(&Expression::Binary {
        operator: op,
        left: Box::new(value),
        right: Box::new(ctx.value(right)?),
    })
}

fn scalar(expr: &Expression) -> Option<Expression> {
    match portable_constants::fold(expr, 0)? {
        Constant::Text(value) => Some(Expression::Text(value)),
        Constant::Number(value) => Some(Expression::Number(value)),
        Constant::Boolean(value) => Some(Expression::Boolean(value)),
        Constant::Null => Some(Expression::Null),
    }
}

pub fn text(value: &Expression) -> Option<String> {
    portable_constants::fold(value, 0).map(|value| value.text())
}

fn template(parts: &[TemplatePart], ctx: &mut Evaluation<'_>) -> Option<Expression> {
    let mut out = String::new();
    for part in parts {
        let value = match part {
            TemplatePart::Text(value) => value.clone(),
            TemplatePart::Name(name) => text(ctx.names.get(name)?)?,
            TemplatePart::Expression(expr) => text(&ctx.value(expr)?)?,
            TemplatePart::Command(_) => return None,
        };
        if out.len().saturating_add(value.len()) > 1_048_576 {
            return None;
        }
        out.push_str(&value);
    }
    Some(Expression::Text(out))
}

fn index_value(value: Expression, key: Expression) -> Option<Expression> {
    match (value, key) {
        (Expression::Array(items), Expression::Number(text)) => {
            let index = text.parse::<i128>().ok()?;
            Some(
                usize::try_from(index)
                    .ok()
                    .and_then(|at| items.into_iter().nth(at))
                    .unwrap_or(Expression::Null),
            )
        }
        (Expression::Text(text), Expression::Number(number)) => {
            let index = number.parse::<i128>().ok()?;
            Some(
                usize::try_from(index)
                    .ok()
                    .and_then(|at| text.chars().nth(at))
                    .map_or(Expression::Null, |ch| Expression::Text(ch.to_string())),
            )
        }
        (Expression::Record(items), Expression::Text(key)) => {
            property(Expression::Record(items), &key)
        }
        _ => None,
    }
}

fn property(value: Expression, key: &str) -> Option<Expression> {
    match (value, key) {
        (Expression::Record(items), _) => Some(
            items
                .into_iter()
                .find(|(name, _)| name == key)
                .map_or(Expression::Null, |(_, val)| val),
        ),
        (Expression::Array(items), "length") => Some(Expression::Number(items.len().to_string())),
        (Expression::Text(text), "length") => {
            Some(Expression::Number(text.chars().count().to_string()))
        }
        _ => None,
    }
}
