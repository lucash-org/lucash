//! A bounded decimal successor using only character operations, not Bash
//! arithmetic or re-evaluation of stored values.

use crate::{
    expression::{Expression, Operator},
    portable_values::attribute_guard,
};

const REST: &str = "_lsh_portable_json_increment_rest";
const CARRY: &str = "_lsh_portable_json_increment_carry";
const FAIL: &str =
    "builtin printf '%s\\n' 'Bash target: unsupported decimal increment' >&2; builtin exit 2";

pub(super) fn binding(name: &str, raw: &str) -> Option<String> {
    if !is_successor(name, raw) {
        return None;
    }
    Some(successor(name, Scope::NewLocal))
}

/// Where a proven decimal successor stores its value and scratch state.
#[derive(Clone, Copy)]
pub enum Scope {
    /// Initialize a typed local binding.
    NewLocal,
    /// Mutate an existing caller-visible scalar from a function.
    ExistingWithLocalScratch,
    /// Mutate an existing top-level scalar.
    ExistingWithGlobalScratch,
}

/// Recognize exactly one canonical successor expression, without evaluating it.
pub fn is_successor(name: &str, raw: &str) -> bool {
    let Some(arithmetic) = raw
        .strip_prefix("$((")
        .and_then(|raw| raw.strip_suffix("))"))
    else {
        return false;
    };
    matches!(crate::expression::parse(arithmetic), Ok(Expression::Binary {
        operator: Operator::Add, left, right
    }) if *left == Expression::Name(name.to_owned()) && *right == Expression::Number("1".to_owned()))
}

/// Validate a nonnegative canonical decimal before doing any character
/// operations; values wider than 18 digits or nonnumeric text fail closed.
pub fn guard_decimal(name: &str) -> String {
    format!(
        r#"case "${{{name}}}" in (0|[123456789]*) ;; (*) {FAIL};; esac;
case "${{{name}}}" in (*[!0123456789]*) {FAIL};; esac;
builtin test "${{#{name}}}" -le 18 || {{ {FAIL}; }}"#
    )
    .replace('\n', " ")
}

/// A decimal successor with no shell arithmetic or dynamic code evaluation.
pub fn successor(name: &str, scope: Scope) -> String {
    let guard = attribute_guard(name);
    let (rest_guard, carry_guard) = (attribute_guard(REST), attribute_guard(CARRY));
    let init = match scope {
        Scope::NewLocal => format!(
            "builtin local {name}=\"${{{name}:-0}}\" {REST}='' {CARRY}='' || builtin exit 2"
        ),
        Scope::ExistingWithLocalScratch => format!(
            "{name}=\"${{{name}:-0}}\"; builtin local {REST}='' {CARRY}='' || builtin exit 2"
        ),
        Scope::ExistingWithGlobalScratch => format!(
            "{name}=\"${{{name}:-0}}\"; builtin declare {REST}='' {CARRY}='' || builtin exit 2"
        ),
    };
    let numeric = guard_decimal(name);
    let branches = (0..9)
        .map(|digit| {
            format!(
                "(*{digit}) {name}=\"${{{REST}%?}}{}${{{CARRY}}}\"; break;;",
                digit + 1
            )
        })
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        r#"{{ {guard}; {rest_guard}; {carry_guard}; {init}; {numeric};
{REST}=${{{name}}}; while builtin :; do case "${{{REST}}}" in (*9) {REST}=${{{REST}%?}}; {CARRY}=0${{{CARRY}}};; {branches} ('') {name}=1${{{CARRY}}}; break;; (*) {FAIL};; esac; done;
builtin unset {REST} {CARRY} || builtin exit 2; }}"#
    ).replace('\n', " ")
}
