//! Closed nested arrays use the same compact JSON text as Lucash's Bash elements.

use crate::{
    declaration::single_quoted,
    expression::Expression,
    portable_eval,
    types::{self, Shape, View},
};

/// A bounded, already evaluated literal expression.
#[derive(Clone, Copy)]
struct Tree<'a>(&'a Expression);

impl<'a> Shape<'a> for Tree<'a> {
    fn view(self) -> View<'a, Self> {
        match self.0 {
            Expression::Text(text) => View::Text(text),
            Expression::Number(text) => View::Number(text),
            Expression::Boolean(flag) => View::Boolean(*flag),
            Expression::Array(items) => View::Array(items.iter().map(Self).collect()),
            Expression::Record(entries) => View::Record(
                entries
                    .iter()
                    .map(|(key, value)| (key.as_str(), Self(value)))
                    .collect(),
            ),
            Expression::Null
            | Expression::Template(_)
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
            | Expression::Binary { .. } => View::Null,
        }
    }
}

/// Produce an indexed array of scalar or compact JSON elements after proving
/// its literal shape. Never evaluate a shell name or a command.
pub fn nested_array(expr: &Expression, ty: &str) -> Option<(bool, String)> {
    let value = portable_eval::evaluate(expr, &portable_eval::Bindings::new(), &mut 4096, 0)?;
    let Expression::Array(items) = &value else {
        return None;
    };
    if !items
        .iter()
        .any(|item| matches!(item, Expression::Array(_) | Expression::Record(_)))
    {
        return None;
    }
    if !ty.is_empty() && !types::accepts(&types::parse(ty).ok()?, Tree(&value)) {
        return None;
    }
    let words = items.iter().map(element).collect::<Option<Vec<_>>>()?;
    Some((true, format!("({})", words.join(" "))))
}

/// Compile a closed record into literal-key Bash associative-array words.
pub fn closed_record(expr: &Expression, ty: &str) -> Option<String> {
    let value = portable_eval::evaluate_mode(
        expr,
        &portable_eval::Bindings::new(),
        &mut 4096,
        (0, crate::portable::RuntimeChecks::Erase),
    )?;
    if !ty.is_empty() && !types::accepts(&types::parse(ty).ok()?, Tree(&value)) {
        return None;
    }
    record_words(&value)
}

fn record_words(value: &Expression) -> Option<String> {
    let Expression::Record(entries) = value else {
        return None;
    };
    let mut keys = std::collections::BTreeSet::new();
    let words = entries
        .iter()
        .map(|(key, entry)| {
            crate::signature::identifier(key)?;
            if !keys.insert(key.as_str()) {
                return None;
            }
            Some(format!("[{key}]={}", element(entry)?))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(format!("({})", words.join(" ")))
}

fn element(value: &Expression) -> Option<String> {
    let text = match value {
        Expression::Text(text) | Expression::Number(text) => text.clone(),
        Expression::Boolean(flag) => flag.to_string(),
        Expression::Null => String::new(),
        Expression::Array(_) | Expression::Record(_) => json(value)?,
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
        | Expression::Binary { .. } => return None,
    };
    (!text.contains(['\0', '\x01', '\x7f'])).then(|| single_quoted(&text))
}

/// Compact JSON from a proven value.
pub fn json(value: &Expression) -> Option<String> {
    match value {
        Expression::Text(text) => json_string(text),
        Expression::Number(number) if canonical_number(number) => Some(number.clone()),
        Expression::Number(number) => json_string(number),
        Expression::Boolean(flag) => Some(flag.to_string()),
        Expression::Null => Some("null".to_owned()),
        Expression::Array(items) => {
            let elements = items.iter().map(json).collect::<Option<Vec<_>>>()?;
            Some(format!("[{}]", elements.join(",")))
        }
        Expression::Record(entries) => {
            let pairs = entries
                .iter()
                .map(|(key, item)| Some(format!("{}:{}", json_string(key)?, json(item)?)))
                .collect::<Option<Vec<_>>>()?;
            Some(format!("{{{}}}", pairs.join(",")))
        }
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

fn canonical_number(number: &str) -> bool {
    let unsigned = number.strip_prefix('-').unwrap_or(number);
    let whole = unsigned.split('.').next().unwrap_or_default();
    types::is_number(number)
        && !number.starts_with('+')
        && (whole == "0" || !whole.starts_with('0'))
}

fn json_string(text: &str) -> Option<String> {
    if text.chars().any(char::is_control) {
        return None;
    }
    Some(format!(
        "\"{}\"",
        text.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}

/// Convert exact single-quoted JSON array literals by checking their shape
/// and round-tripping through the closed-expression JSON serializer.
pub fn literal_json_array(raw: &str, ty: &str) -> Option<String> {
    let expected = types::parse(ty).ok()?;
    if !matches!(expected, types::Type::Array(_)) {
        return None;
    }
    let Expression::Array(items) = literal_json_value(raw, &expected)? else {
        return None;
    };
    let words = items.iter().map(element).collect::<Option<Vec<_>>>()?;
    Some(format!("({})", words.join(" ")))
}

/// Convert an exact single-quoted JSON object to literal associative words.
pub fn literal_json_record(raw: &str, ty: &str) -> Option<String> {
    let expected = types::parse(ty).ok()?;
    if !matches!(expected, types::Type::Record(..) | types::Type::Object(_)) {
        return None;
    }
    record_words(&literal_json_value(raw, &expected)?)
}

fn literal_json_value(raw: &str, expected: &types::Type) -> Option<Expression> {
    let text = raw.strip_prefix('\'')?.strip_suffix('\'')?;
    if text.contains('\'') || text.len() > 65536 {
        return None;
    }
    let compact = json_tokens(text)?;
    let expr = crate::expression::parse(&compact).ok()?;
    if json(&expr)? != compact || !types::accepts(expected, Tree(&expr)) {
        return None;
    }
    Some(expr)
}

fn json_tokens(text: &str) -> Option<String> {
    let mut chars = text.chars().peekable();
    let mut result = String::with_capacity(text.len());
    let mut depth = 0u8;
    let mut last_atom = false;
    while let Some(ch) = chars.next() {
        match ch {
            ' ' | '\t' | '\r' | '\n' => continue,
            '[' | '{' => depth = depth.checked_add(1)?,
            ']' | '}' => depth = depth.checked_sub(1)?,
            ':' | ',' => (),
            _ => {
                if last_atom {
                    return None;
                }
                result.push_str(&json_atom(ch, &mut chars)?);
                last_atom = true;
                continue;
            }
        }
        if depth > 64 {
            return None;
        }
        result.push(ch);
        last_atom = false;
    }
    (depth == 0).then_some(result)
}

fn json_atom(first: char, chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<String> {
    if first == '"' {
        return json_quoted(chars);
    }
    let mut atom = first.to_string();
    while let Some(ch) = chars.next_if(|ch| ch.is_ascii_alphanumeric() || *ch == '.') {
        atom.push(ch);
    }
    (matches!(atom.as_str(), "true" | "false" | "null") || canonical_number(&atom)).then_some(atom)
}

fn json_quoted(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<String> {
    let mut text = String::from("\"");
    while let Some(ch) = chars.next() {
        text.push(ch);
        match ch {
            '"' => return Some(text),
            '\\' => {
                let escaped = chars.next()?;
                if !matches!(escaped, '"' | '\\') {
                    return None;
                }
                text.push(escaped);
            }
            '$' => return None,
            other if other.is_control() => return None,
            _ => (),
        }
    }
    None
}
