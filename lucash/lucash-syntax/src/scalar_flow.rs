//! Exact facts for an unconditional initial scalar prefix.
//!
//! Inferred vars keep their initial tag, but unlike explicit
//! annotations can take arbitrary later shell text. A known assignment may
//! therefore change the kind restored by a subsequent expression read.

use std::collections::BTreeMap;

use crate::{
    declaration,
    expression::{self, Expression, Operator},
    portable_eval, portable_records,
    types::{self, Type},
};

/// Facts at a declaration and optional source rewrites for opt-in erasure.
#[derive(Default)]
pub struct Flow {
    facts: BTreeMap<usize, BTreeMap<String, Type>>,
    rewrites: BTreeMap<usize, String>,
    folded: bool,
}

/// Analyze only a contiguous initial sequence. No assumptions are propagated
/// through shell effects, branches, functions, loops or unrecognized syntax.
pub fn analyze(source: &str) -> Flow {
    let mut state = State::default();
    for (text, line) in source.lines().zip(1..).take(4096) {
        let text = text.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let supported = if let Some(decl) = declaration::parse(text) {
            state.declare(line, &decl)
        } else {
            state.assign(line, text)
        };
        if supported.is_none() {
            break;
        }
    }
    state.flow
}

impl Flow {
    /// Types proved by literal assignments to inferred variables, not by
    /// weakening explicit annotations or diagnostics.
    pub fn types_at(&self, line: usize) -> impl Iterator<Item = (&String, &Type)> {
        self.facts
            .get(&line)
            .into_iter()
            .flat_map(|facts| facts.iter())
    }

    /// Replace known safe scalar arithmetic with exact literal assignments,
    /// and fold dependent declarations only when the target needs the facts.
    pub(crate) fn rewrite(&self, source: &str) -> Option<String> {
        if !self.folded {
            return None;
        }
        let lines = source
            .lines()
            .zip(1..)
            .map(|(text, line)| self.rewrites.get(&line).map_or(text, String::as_str))
            .collect::<Vec<_>>();
        let newline = if source.ends_with('\n') { "\n" } else { "" };
        Some(format!("{}{newline}", lines.join("\n")))
    }
}

#[derive(Default)]
struct State {
    flow: Flow,
    names: portable_eval::Bindings,
    tags: BTreeMap<String, Type>,
    refined: BTreeMap<String, Type>,
}

impl State {
    fn declare(&mut self, line: usize, decl: &declaration::Declaration<'_>) -> Option<()> {
        if !self.refined.is_empty() {
            self.flow.facts.insert(line, self.refined.clone());
        }
        if self.names.len() >= 64
            || portable_records::special(decl.name())
            || self.names.contains_key(decl.name())
        {
            return None;
        }
        let parsed = decl.expression()?;
        let value = portable_eval::evaluate_mode(
            &parsed,
            &self.names,
            &mut 4096,
            (0, crate::portable::RuntimeChecks::Erase),
        )?;
        let kind = scalar_kind(&value)?;
        if !decl.type_text().is_empty() {
            return decl.is_const().then_some(());
        }
        if !decl.is_const() {
            self.tags.insert(decl.name().to_owned(), kind);
        }
        self.maybe_fold(line, decl, &value)?;
        self.names.insert(decl.name().to_owned(), value);
        Some(())
    }

    fn maybe_fold(
        &mut self,
        line: usize,
        decl: &declaration::Declaration<'_>,
        value: &Expression,
    ) -> Option<()> {
        use crate::portable::RuntimeChecks::Erase;
        let aliases = crate::portable_erase::Aliases::new();
        if decl.portable_bash(None, Erase, &aliases).is_some() || self.refined.is_empty() {
            return Some(());
        }
        if !decl.is_const() {
            return None;
        }
        decl.portable_bash(Some(value), Erase, &aliases)?;
        let literal = crate::portable_collections::json(value)?;
        if expression::parse(&literal).ok()?.ne(value) {
            return None;
        }
        self.flow
            .rewrites
            .insert(line, format!("const {} = {literal}", decl.name()));
        self.flow.folded = true;
        Some(())
    }

    fn assign(&mut self, line: usize, statement: &str) -> Option<()> {
        let (name, raw) = statement.split_once('=')?;
        crate::signature::identifier(name)?;
        let tag = self.tags.get(name)?;
        let text = if let Some(arithmetic) = raw
            .strip_prefix("$((")
            .and_then(|raw| raw.strip_suffix("))"))
        {
            if arithmetic.contains("--") || arithmetic.contains("++") {
                return None;
            }
            let expression = expression::parse(arithmetic).ok()?;
            let value = exact_integer(&expression, &self.names, 0)?.to_string();
            self.flow.rewrites.insert(line, format!("{name}={value}"));
            value
        } else {
            literal_word(raw)?
        };
        let value = converted(tag, &text);
        self.refined.insert(name.to_owned(), scalar_kind(&value)?);
        self.names.insert(name.to_owned(), value);
        Some(())
    }
}

const fn scalar_kind(value: &Expression) -> Option<Type> {
    match value {
        Expression::Number(_) => Some(Type::Number),
        Expression::Text(_) => Some(Type::String),
        Expression::Boolean(_) => Some(Type::Boolean),
        Expression::Null
        | Expression::Template(_)
        | Expression::Array(_)
        | Expression::Record(_)
        | Expression::Name(_)
        | Expression::Arrow { .. }
        | Expression::Member { .. }
        | Expression::Index { .. }
        | Expression::Optional(_)
        | Expression::Call { .. }
        | Expression::FunctionCall { .. }
        | Expression::Not(_)
        | Expression::Negate(_)
        | Expression::TypeOf(_)
        | Expression::Conditional { .. }
        | Expression::Binary { .. } => None,
    }
}

fn converted(tag: &Type, text: &str) -> Expression {
    if *tag == Type::Number && types::is_number(text.trim()) {
        return Expression::Number(text.trim().to_owned());
    }
    if *tag == Type::Boolean && matches!(text, "true" | "false") {
        return Expression::Boolean(text == "true");
    }
    Expression::Text(text.to_owned())
}

fn literal_word(raw: &str) -> Option<String> {
    let text = raw
        .strip_prefix('\'')
        .and_then(|text| text.strip_suffix('\''))
        .unwrap_or(raw);
    if !text
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | '+'))
    {
        return None;
    }
    Some(text.to_owned())
}

fn bound_integer(name: &str, names: &portable_eval::Bindings) -> Option<i64> {
    let Expression::Number(text) = names.get(name)? else {
        return None;
    };
    decimal(text)
}

fn exact_integer(expr: &Expression, names: &portable_eval::Bindings, depth: usize) -> Option<i64> {
    if depth >= 32 {
        return None;
    }
    let value = match expr {
        Expression::Number(text) => decimal(text)?,
        Expression::Name(name) => bound_integer(name, names)?,
        Expression::Negate(value) if !matches!(value.as_ref(), Expression::Negate(_)) => {
            exact_integer(value, names, depth + 1)?.checked_neg()?
        }
        Expression::Binary {
            operator,
            left,
            right,
        } => {
            let left = exact_integer(left, names, depth + 1)?;
            let right = exact_integer(right, names, depth + 1)?;
            exact_binary(*operator, left, right)?
        }
        Expression::Negate(_)
        | Expression::Text(_)
        | Expression::Template(_)
        | Expression::Boolean(_)
        | Expression::Null
        | Expression::Array(_)
        | Expression::Record(_)
        | Expression::Arrow { .. }
        | Expression::Member { .. }
        | Expression::Index { .. }
        | Expression::Optional(_)
        | Expression::Call { .. }
        | Expression::FunctionCall { .. }
        | Expression::Not(_)
        | Expression::TypeOf(_)
        | Expression::Conditional { .. } => return None,
    };
    (value.unsigned_abs() < 1_000_000_000_000_000_000).then_some(value)
}

const fn exact_binary(operator: Operator, left: i64, right: i64) -> Option<i64> {
    match operator {
        Operator::Add => left.checked_add(right),
        Operator::Subtract => left.checked_sub(right),
        Operator::Coalesce
        | Operator::Or
        | Operator::And
        | Operator::Equal
        | Operator::NotEqual
        | Operator::Less
        | Operator::LessOrEqual
        | Operator::Greater
        | Operator::GreaterOrEqual
        | Operator::Multiply
        | Operator::Divide
        | Operator::Remainder => None,
    }
}

fn decimal(text: &str) -> Option<i64> {
    let parsed = text.parse::<i64>().ok()?;
    (parsed.to_string() == text).then_some(parsed)
}
