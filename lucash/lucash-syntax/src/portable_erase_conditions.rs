//! Primitive comparisons for the explicit type-erasure target.
//! Numeric operations use bounded decimal text, never shell arithmetic evaluation.

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    declaration::single_quoted,
    expression::{Expression, Operator},
    portable_constants::{self, Constant},
    portable_values::readable_scalar_guard,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Numeric,
    Boolean,
    ReadonlyTextArray,
    LoopText,
    Other,
}

/// Primitive annotations proved active at this condition's source location.
#[derive(Clone, Default)]
pub struct Hints(BTreeMap<String, Kind>);

impl Hints {
    /// Record one declaration; repeated or conflicting facts are ambiguous.
    pub fn record(&mut self, name: &str, ty: &str) {
        let kind = match ty {
            "number" | "integer" => Kind::Numeric,
            "boolean" => Kind::Boolean,
            _ => Kind::Other,
        };
        self.record_kind(name, kind);
    }

    /// Record a dominating closed readonly array of literal text elements.
    pub fn record_text_array(&mut self, name: &str) {
        self.record_kind(name, Kind::ReadonlyTextArray);
    }

    /// Test whether a readonly text-array binding dominates this site.
    pub fn text_array(&self, name: &str) -> bool {
        self.0.get(name) == Some(&Kind::ReadonlyTextArray)
    }

    /// Bind one proven text element within the current loop iteration.
    pub fn bind_loop_text(&mut self, name: &str) {
        if !crate::portable_prefix::special(name) {
            self.0.insert(name.to_owned(), Kind::LoopText);
        }
    }

    /// Check that the loop element remained a scalar text binding.
    pub fn loop_text(&self, name: &str) -> bool {
        self.0.get(name) == Some(&Kind::LoopText)
    }

    /// Whether scope tracking proved this name is no longer a loop text binding.
    pub fn non_loop_text(&self, name: &str) -> bool {
        self.0.get(name).is_some_and(|kind| *kind != Kind::LoopText)
    }

    /// Text names proved for this particular condition.
    pub fn text_names(&self) -> BTreeSet<String> {
        self.0
            .iter()
            .filter(|(_, kind)| **kind == Kind::LoopText)
            .map(|(name, _)| name.clone())
            .collect()
    }

    fn record_kind(&mut self, name: &str, kind: Kind) {
        if !crate::portable_prefix::special(name) {
            self.0
                .entry(name.to_owned())
                .and_modify(|old| *old = Kind::Other)
                .or_insert(kind);
        }
    }

    /// Discard an opaque redeclaration.
    pub fn invalidate(&mut self, name: &str) {
        self.0.insert(name.to_owned(), Kind::Other);
    }

    /// Retain only facts that agree on each incoming control-flow path.
    pub fn retain_shared(&mut self, other: &Self) {
        self.0.retain(|name, kind| other.0.get(name) == Some(kind));
    }

    /// Discard all facts when an operation can change scope dynamically.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// Emit a guarded comparison, explicitly limited to signed 18-digit integers
/// for dynamically typed numeric text. Reject unknown expression semantics.
pub fn lower(expr: &Expression, hints: &Hints, depth: usize) -> Option<String> {
    if depth >= 64 {
        return None;
    }
    if let Some(test) = portable_constants::test(expr) {
        return Some(test);
    }
    match expr {
        Expression::Name(name) if hints.0.get(name) == Some(&Kind::Boolean) => {
            let (guard, word) = variable(name, Kind::Boolean);
            Some(format!("{{ {guard}builtin test {word} = true; }}"))
        }
        Expression::Not(expr) => Some(format!("! {{ {}; }}", lower(expr, hints, depth + 1)?)),
        Expression::Binary {
            operator,
            left,
            right,
        } => binary(*operator, (left, right), hints, depth),
        Expression::Text(_)
        | Expression::Template(_)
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
        | Expression::Arrow { .. }
        | Expression::Negate(_)
        | Expression::TypeOf(_)
        | Expression::Conditional { .. } => None,
    }
}

fn binary(
    op: Operator,
    (left, right): (&Expression, &Expression),
    hints: &Hints,
    depth: usize,
) -> Option<String> {
    if matches!(op, Operator::And | Operator::Or) {
        let logic = if op == Operator::And { "&&" } else { "||" };
        return Some(format!(
            "{{ {}; }} {logic} {{ {}; }}",
            lower(left, hints, depth + 1)?,
            lower(right, hints, depth + 1)?
        ));
    }
    let operator = match op {
        Operator::Equal => "-eq",
        Operator::NotEqual => "-ne",
        Operator::Less => "-lt",
        Operator::LessOrEqual => "-le",
        Operator::Greater => "-gt",
        Operator::GreaterOrEqual => "-ge",
        Operator::Coalesce
        | Operator::Or
        | Operator::And
        | Operator::Add
        | Operator::Subtract
        | Operator::Multiply
        | Operator::Divide
        | Operator::Remainder => return None,
    };
    let (left_guard, lhs) = numeric(left, hints)?;
    let (right_guard, rhs) = numeric(right, hints)?;
    Some(format!(
        "{{ {left_guard}{right_guard}builtin test {lhs} {operator} {rhs}; }}"
    ))
}

fn numeric(expr: &Expression, hints: &Hints) -> Option<(String, String)> {
    if let Expression::Name(name) = expr
        && hints.0.get(name) == Some(&Kind::Numeric)
    {
        return Some(variable(name, Kind::Numeric));
    }
    let Constant::Number(value) = portable_constants::fold(expr, 0)? else {
        return None;
    };
    let digits = value.strip_prefix(['+', '-']).unwrap_or(&value);
    (digits.len() <= 18 && !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| (String::new(), single_quoted(&value)))
}

fn variable(name: &str, kind: Kind) -> (String, String) {
    let guard = readable_scalar_guard(name);
    let word = format!("\"${{{name}-}}\"");
    let expression = match kind {
        Kind::Numeric => "^[-+]?[0123456789]{1,18}$",
        Kind::Boolean => "^(true|false)$",
        Kind::ReadonlyTextArray | Kind::LoopText | Kind::Other => "^$",
    };
    let error = single_quoted(&format!(
        "Bash target: {name} is not a supported primitive condition value"
    ));
    (
        format!(
            "{guard}; (builtin shopt -u nocasematch; [[ {word} =~ {expression} ]]) || {{ builtin printf '%s\\n' {error} >&2; builtin exit 2; }}; "
        ),
        word,
    )
}
