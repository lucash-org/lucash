//! Lower runtime string predicates in scope-checked portable array loops.

use std::collections::BTreeSet;

use crate::{
    declaration::single_quoted,
    expression::{Expression, Operator},
    portable_constants,
    portable_values::attribute_guard,
};

/// Emit a checked boolean expression, with short-circuit evaluation. Only
/// names known to bind a scalar text loop element and closed text literals
/// are interpreted as strings.
pub fn lower(expr: &Expression, names: &BTreeSet<String>, depth: usize) -> Option<String> {
    if depth >= 64 {
        return None;
    }
    if let Some(test) = portable_constants::test(expr) {
        return Some(test);
    }
    if let Expression::Binary {
        operator,
        left,
        right,
    } = expr
    {
        return binary(*operator, (left, right), names, depth);
    }
    if let Expression::Not(operand) = expr {
        return Some(format!("! {{ {}; }}", lower(operand, names, depth + 1)?));
    }
    if let Expression::Call {
        receiver,
        method,
        arguments,
    } = expr
    {
        return method_test(receiver, method, arguments, names);
    }
    None
}

fn binary(
    op: Operator,
    (left, right): (&Expression, &Expression),
    names: &BTreeSet<String>,
    depth: usize,
) -> Option<String> {
    if matches!(op, Operator::Equal | Operator::NotEqual) {
        let comparison = if op == Operator::Equal { "=" } else { "!=" };
        return compare(comparison, left, right, names);
    }
    if matches!(op, Operator::And | Operator::Or) {
        let logic = if op == Operator::And { "&&" } else { "||" };
        return Some(format!(
            "{{ {}; }} {logic} {{ {}; }}",
            lower(left, names, depth + 1)?,
            lower(right, names, depth + 1)?
        ));
    }
    None
}

fn compare(
    op: &str,
    left: &Expression,
    right: &Expression,
    names: &BTreeSet<String>,
) -> Option<String> {
    let (left_guard, lhs) = word(left, names)?;
    let (right_guard, rhs) = word(right, names)?;
    Some(format!(
        "{{ {left_guard}{right_guard}builtin test {lhs} {op} {rhs}; }}"
    ))
}

fn method_test(
    receiver: &Expression,
    method: &str,
    args: &[Expression],
    names: &BTreeSet<String>,
) -> Option<String> {
    let [part] = args else { return None };
    let (left_guard, value) = word(receiver, names)?;
    let (right_guard, text) = word(part, names)?;
    let pattern = match method {
        "startsWith" => format!("{text}*"),
        "endsWith" => format!("*{text}"),
        "includes" => format!("*{text}*"),
        _ => return None,
    };
    Some(format!(
        "{{ {left_guard}{right_guard}(builtin shopt -u nocasematch; [[ {value} == {pattern} ]]); }}"
    ))
}

fn word(expr: &Expression, names: &BTreeSet<String>) -> Option<(String, String)> {
    if let Expression::Name(name) = expr
        && names.contains(name)
    {
        let guard = attribute_guard(name);
        let missing = single_quoted(&format!("Bash target: {name} is unset"));
        return Some((
            format!(
                "{guard}; builtin test \"${{{name}+x}}\" = x || {{ builtin printf '%s\\n' {missing} >&2; builtin exit 2; }}; "
            ),
            format!("\"${{{name}}}\""),
        ));
    }
    let portable_constants::Constant::Text(text) = portable_constants::fold(expr, 0)? else {
        return None;
    };
    (!text.contains('\0')).then(|| (String::new(), single_quoted(&text)))
}
