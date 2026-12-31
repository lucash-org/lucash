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
    let arithmetic = raw.strip_prefix("$((")?.strip_suffix("))")?;
    let Expression::Binary {
        operator: Operator::Add,
        left,
        right,
    } = crate::expression::parse(arithmetic).ok()?
    else {
        return None;
    };
    if *left != Expression::Name(name.to_owned()) || *right != Expression::Number("1".to_owned()) {
        return None;
    }
    let guard = attribute_guard(name);
    let (rest_guard, carry_guard) = (attribute_guard(REST), attribute_guard(CARRY));
    let branches = (0..9)
        .map(|digit| {
            format!(
                "(*{digit}) {name}=\"${{{REST}%?}}{}${{{CARRY}}}\"; break;;",
                digit + 1
            )
        })
        .collect::<Vec<_>>()
        .join(" ");
    Some(format!(
        r#"{{ {guard}; {rest_guard}; {carry_guard}; builtin local {name}="${{{name}:-0}}" {REST}='' {CARRY}='' || builtin exit 2;
case "${{{name}}}" in (0|[123456789]*) ;; (*) {FAIL};; esac;
case "${{{name}}}" in (*[!0123456789]*) {FAIL};; esac;
builtin test "${{#{name}}}" -le 18 || {{ {FAIL}; }};
{REST}=${{{name}}}; while builtin :; do case "${{{REST}}}" in (*9) {REST}=${{{REST}%?}}; {CARRY}=0${{{CARRY}}};; {branches} ('') {name}=1${{{CARRY}}}; break;; (*) {FAIL};; esac; done;
builtin unset {REST} {CARRY} || builtin exit 2; }}"#
    ).replace('\n', " "))
}
