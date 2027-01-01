//! Closed value shapes and exact JSON transform words.

use std::collections::{BTreeMap, BTreeSet};

use crate::{expression::Expression, portable_records, signature::identifier};

use super::shell;

/// Restrict to homogeneous, nonempty collections of scalars and one nested
/// collection layer. This avoids ambiguous inferred union conversions.
pub(super) fn homogeneous_type(value: &Expression, depth: usize) -> Option<String> {
    match value {
        Expression::Text(_) => Some("string".to_owned()),
        Expression::Number(_) => Some("number".to_owned()),
        Expression::Boolean(_) => Some("boolean".to_owned()),
        Expression::Null if depth == 0 => Some("null".to_owned()),
        Expression::Array(items) if depth < 2 => {
            let ty = common_type(items.iter(), depth + 1)?;
            Some(format!("{ty}[]"))
        }
        Expression::Record(entries) if depth < 2 => {
            let ty = common_type(entries.iter().map(|(_, entry)| entry), depth + 1)?;
            let mut keys = BTreeSet::new();
            for (key, _) in entries {
                identifier(key)?;
                if !keys.insert(key) {
                    return None;
                }
            }
            Some(format!("Record<string, {ty}>"))
        }
        Expression::Template(_)
        | Expression::Null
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

fn common_type<'value>(
    mut items: impl Iterator<Item = &'value Expression>,
    depth: usize,
) -> Option<String> {
    let first = homogeneous_type(items.next()?, depth)?;
    items
        .all(|item| homogeneous_type(item, depth).as_ref() == Some(&first))
        .then_some(first)
}

/// A top-level associative Bash value is read back in sorted key order.
pub(super) fn shell_order(mut value: Expression) -> Expression {
    if let Expression::Record(entries) = &mut value {
        entries.sort_by(|left, right| left.0.cmp(&right.0));
    }
    value
}

pub(super) fn literal_source(value: &Expression) -> Option<String> {
    let source = crate::portable_collections::json(value)?;
    (crate::expression::parse(&source).ok()?.eq(value)).then_some(source)
}

pub(super) fn json_word(
    word: &str,
    bindings: &BTreeMap<String, Expression>,
    missing: &mut BTreeSet<String>,
) -> Option<String> {
    if !word.contains("@J}") {
        return shell::literal(word);
    }
    let mut raw = word.strip_prefix('"')?.strip_suffix('"')?;
    let mut result = String::new();
    let mut replaced = false;
    while let Some((literal, next)) = raw.split_once("${") {
        append_text(&mut result, literal)?;
        let (name, tail) = next.split_once("@J}")?;
        result.push_str(&crate::portable_collections::json(&lookup(
            name, bindings, missing,
        )?)?);
        if result.len() > 1_048_576 {
            return None;
        }
        replaced = true;
        raw = tail;
    }
    append_text(&mut result, raw)?;
    replaced.then_some(result)
}

fn append_text(result: &mut String, text: &str) -> Option<()> {
    if text.contains(['$', '`', '"', '\\', '\0']) {
        return None;
    }
    result.push_str(text);
    Some(())
}

fn lookup(
    raw: &str,
    bindings: &BTreeMap<String, Expression>,
    missing: &mut BTreeSet<String>,
) -> Option<Expression> {
    let (name, index) = raw
        .split_once('[')
        .map_or(Some((raw, None)), |(name, tail)| {
            Some((name, Some(tail.strip_suffix(']')?)))
        })?;
    identifier(name)?;
    if let Some(key) = index
        && identifier(key).is_none()
        && (key.is_empty() || !key.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return None;
    }
    if portable_records::special(name) {
        return None;
    }
    let Some(value) = bindings.get(name) else {
        missing.insert(name.to_owned());
        return Some(Expression::Null);
    };
    let Some(index) = index else {
        return Some(value.clone());
    };
    element(value, index)
}

fn element(value: &Expression, index: &str) -> Option<Expression> {
    match value {
        Expression::Array(items) => Some(
            items
                .get(index.parse::<usize>().ok()?)
                .cloned()
                .unwrap_or(Expression::Null),
        ),
        Expression::Record(entries) => {
            identifier(index)?;
            Some(
                entries
                    .iter()
                    .find(|(key, _)| key == index)
                    .map_or(Expression::Null, |(_, entry)| entry.clone()),
            )
        }
        Expression::Text(_) | Expression::Number(_) | Expression::Boolean(_) => {
            Some(if index == "0" {
                value.clone()
            } else {
                Expression::Null
            })
        }
        Expression::Null => Some(Expression::Null),
        Expression::Template(_)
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
