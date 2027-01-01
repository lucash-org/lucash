//! Closed, pure scalar expressions for the standalone Bash target.

use crate::{
    arithmetic::{self, Arithmetic},
    declaration::single_quoted,
    expression::{Expression, Operator, TemplatePart},
    operators::{Scalar, compare},
};

/// A scalar whose value can be proved without inspecting shell state.
#[derive(Debug, PartialEq, Eq)]
pub enum Constant {
    Text(String),
    Number(String),
    Boolean(bool),
    Null,
}

impl Constant {
    fn scalar(&self) -> Scalar<'_> {
        match self {
            Self::Text(value) => Scalar::Text(value),
            Self::Number(value) => Scalar::Number(value),
            Self::Boolean(value) => Scalar::Boolean(*value),
            Self::Null => Scalar::Null,
        }
    }

    /// The literal text of the scalar in a shell element.
    pub fn text(&self) -> String {
        match self {
            Self::Text(text) | Self::Number(text) => text.clone(),
            Self::Boolean(flag) => flag.to_string(),
            Self::Null => String::new(),
        }
    }

    /// Whether a scalar matches one of the supported type annotations.
    pub fn matches(&self, ty: &str) -> bool {
        match (ty, self) {
            ("", _)
            | ("string", Self::Text(_))
            | ("number", Self::Number(_))
            | ("boolean", Self::Boolean(_))
            | ("null", Self::Null) => true,
            ("integer", Self::Number(value)) => crate::types::is_integer(value),
            _ => false,
        }
    }

    const fn flag(&self) -> Option<bool> {
        match self {
            Self::Boolean(flag) => Some(*flag),
            Self::Text(_) | Self::Number(_) | Self::Null => None,
        }
    }

    const fn type_name(&self) -> &str {
        match self {
            Self::Text(_) => "string",
            Self::Number(_) => "number",
            Self::Boolean(_) => "boolean",
            Self::Null => "null",
        }
    }
}

/// Evaluate only closed scalar expressions, with the same arithmetic and
/// comparison rules as Lucash. Never execute effects or read a shell name.
pub fn fold(expression: &Expression, depth: usize) -> Option<Constant> {
    if depth >= 64 {
        return None;
    }
    let child = |inner| fold(inner, depth + 1);
    match expression {
        Expression::Text(text) => Some(Constant::Text(text.clone())),
        Expression::Number(number) => Some(Constant::Number(number.clone())),
        Expression::Boolean(flag) => Some(Constant::Boolean(*flag)),
        Expression::Null => Some(Constant::Null),
        Expression::Not(operand) => Some(Constant::Boolean(!child(operand)?.flag()?)),
        Expression::Negate(operand) => match child(operand)? {
            Constant::Number(number) => Some(Constant::Number(arithmetic::negate(&number).ok()?)),
            Constant::Text(_) | Constant::Boolean(_) | Constant::Null => None,
        },
        Expression::TypeOf(operand) => Some(Constant::Text(child(operand)?.type_name().to_owned())),
        Expression::Binary {
            operator,
            left,
            right,
        } => binary(*operator, left, right, depth + 1),
        Expression::Conditional {
            condition,
            then,
            otherwise,
        } => child(if child(condition)?.flag()? {
            then
        } else {
            otherwise
        }),
        Expression::Template(parts) => fold_template(parts, depth + 1),
        Expression::Array(_)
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

fn fold_template(parts: &[TemplatePart], depth: usize) -> Option<Constant> {
    let pieces = parts.iter().map(|part| match part {
        TemplatePart::Text(text) => Some(text.clone()),
        TemplatePart::Expression(expression) => Some(fold(expression, depth)?.text()),
        TemplatePart::Command(_) | TemplatePart::Name(_) => None,
    });
    Some(Constant::Text(pieces.collect::<Option<Vec<_>>>()?.concat()))
}

fn binary(
    operator: Operator,
    left: &Expression,
    right: &Expression,
    depth: usize,
) -> Option<Constant> {
    let left = fold(left, depth)?;
    match operator {
        Operator::Coalesce => {
            if left == Constant::Null {
                fold(right, depth)
            } else {
                Some(left)
            }
        }
        Operator::And | Operator::Or => {
            let decides = operator == Operator::Or;
            let flag = left.flag()?;
            let value = if flag == decides {
                flag
            } else {
                fold(right, depth)?.flag()?
            };
            Some(Constant::Boolean(value))
        }
        Operator::Equal
        | Operator::NotEqual
        | Operator::Less
        | Operator::LessOrEqual
        | Operator::Greater
        | Operator::GreaterOrEqual
        | Operator::Add
        | Operator::Subtract
        | Operator::Multiply
        | Operator::Divide
        | Operator::Remainder => combine(operator, &left, &fold(right, depth)?),
    }
}

fn combine(operator: Operator, left: &Constant, right: &Constant) -> Option<Constant> {
    if operator.is_comparison() {
        return Some(Constant::Boolean(
            compare(operator, left.scalar(), right.scalar()).ok()?,
        ));
    }
    match arithmetic::arithmetic(operator, left.scalar(), right.scalar()).ok()? {
        Arithmetic::Number(value) => Some(Constant::Number(value)),
        Arithmetic::Text(value) => Some(Constant::Text(value)),
    }
}

/// Lower a pure constant scalar to a quoted Bash assignment word. Null
/// uses an empty indexed array, preserving its zero-word expansion.
pub fn assignment(expression: &Expression, ty: &str) -> Option<(bool, String)> {
    let value = fold(expression, 0)?;
    if !value.matches(ty) {
        return None;
    }
    if value == Constant::Null {
        return Some((true, "()".to_owned()));
    }
    let text = value.text();
    (!text.contains('\0')).then(|| (false, single_quoted(&text)))
}

/// Lower a closed boolean expression into a builtin Bash condition.
pub fn test(expression: &Expression) -> Option<String> {
    let flag = fold(expression, 0)?.flag()?;
    Some(format!("builtin test 1 = {}", u8::from(flag)))
}
