//! Values that can lower to ordinary Bash assignments without a runtime.

use crate::{
    arithmetic::{self, Arithmetic},
    declaration::single_quoted,
    expression::{Expression, TemplatePart},
    operators::Scalar,
};

/// A value that can be stored without recreating the Lucash evaluator.
/// Mutable arrays and non-text annotated variables would need assignment
/// checks; do not silently discard those checks.
pub fn literal(expression: &Expression, ty: &str, keyword: &str) -> Option<(bool, String)> {
    if matches!(ty, "" | "string") {
        if let Some(value) = literal_text(expression) {
            return Some((false, value));
        }
        if let Expression::Template(parts) = expression {
            return Some((false, template(parts)?));
        }
    }
    if keyword == "const" {
        constant(expression, ty)
    } else {
        None
    }
}

fn constant(expression: &Expression, ty: &str) -> Option<(bool, String)> {
    if matches!(ty, "" | "number" | "integer")
        && let Some(number) = number(expression, 0)
    {
        if ty == "integer" && !crate::types::is_integer(&number) {
            return None;
        }
        return Some((false, single_quoted(&number)));
    }
    if let Expression::Boolean(value) = expression
        && matches!(ty, "" | "boolean")
    {
        return Some((false, single_quoted(&value.to_string())));
    }
    if let Expression::Array(items) = expression
        && matches!(ty, "" | "string[]")
    {
        let words = items.iter().map(literal_text).collect::<Option<Vec<_>>>()?;
        return Some((true, format!("({})", words.join(" "))));
    }
    None
}

/// A quoted Bash word for one literal string.
pub fn literal_text(expression: &Expression) -> Option<String> {
    let Expression::Text(text) = expression else {
        return None;
    };
    (!text.contains('\0')).then(|| single_quoted(text))
}

fn template(parts: &[TemplatePart]) -> Option<String> {
    let words = parts
        .iter()
        .map(|part| match part {
            TemplatePart::Text(text) => (!text.contains('\0')).then(|| single_quoted(text)),
            TemplatePart::Name(name) => Some(format!("\"${{{name}-}}\"")),
            TemplatePart::Command(_) | TemplatePart::Expression(_) => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some(words.join(""))
}

/// Fold only closed numeric expressions using Lucash's own arithmetic rules.
/// Bound recursion; do not evaluate commands, variables or side effects.
fn number(expression: &Expression, depth: usize) -> Option<String> {
    if depth >= 64 {
        return None;
    }
    if let Expression::Number(value) = expression {
        return Some(value.clone());
    }
    if let Expression::Negate(operand) = expression {
        return arithmetic::negate(&number(operand, depth + 1)?).ok();
    }
    let Expression::Binary {
        operator,
        left,
        right,
    } = expression
    else {
        return None;
    };
    if !operator.is_arithmetic() {
        return None;
    }
    let left = number(left, depth + 1)?;
    let right = number(right, depth + 1)?;
    let Arithmetic::Number(value) =
        arithmetic::arithmetic(*operator, Scalar::Number(&left), Scalar::Number(&right)).ok()?
    else {
        return None;
    };
    Some(value)
}

/// Refuse an attributed Bash variable rather than accidentally interpreting a
/// text value as arithmetic, indexing an inherited array, or following a
/// nameref. An ordinary scalar or a new name is safe.
pub fn attribute_guard(name: &str) -> String {
    let message = single_quoted(&format!(
        "Bash target: {name} has unsupported shell attributes"
    ));
    format!(
        "case \"$(builtin declare -p {name} 2>/dev/null || :)\" in ''|'declare -- '*) ;; *) builtin printf '%s\\n' {message} >&2; builtin exit 2;; esac"
    )
}

/// A guarded declaration remains a single shell command in pipelines and
/// AND/OR lists.
pub fn guarded_declaration(name: &str, command: &str) -> String {
    let guard = attribute_guard(name);
    format!("{{ {guard}; {command}; }}")
}

/// A generated guard changes preceding-command state. Do not lower values
/// that directly refer to that state.
pub fn reads_status(text: &str) -> bool {
    let direct = [
        "$?",
        "${?",
        "PIPESTATUS",
        "BASH_COMMAND",
        "BASH_LINENO",
        "LINENO",
    ]
    .iter()
    .any(|name| text.contains(name));
    direct || reads_last_argument(text)
}

fn reads_last_argument(text: &str) -> bool {
    ["$_", "${_"].iter().any(|prefix| {
        text.match_indices(prefix).any(|(offset, _)| {
            let after = text.get(offset + prefix.len()..).unwrap_or_default();
            !after
                .chars()
                .next()
                .is_some_and(|ch| ch == '_' || ch.is_ascii_alphanumeric())
        })
    })
}
