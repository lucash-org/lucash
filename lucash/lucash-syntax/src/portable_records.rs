//! Modern Bash associative declarations restricted to an initial prefix.

use std::collections::BTreeSet;

use crate::{declaration, portable_values::attribute_guard, type_alias, typed_local};

/// All whole-line declarations before the first executable shell statement.
pub fn initial_sites(source: &str) -> BTreeSet<usize> {
    let mut sites = BTreeSet::new();
    for (line, text) in source.lines().enumerate() {
        let text = text.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        if declaration::parse(text).is_some()
            || type_alias::parse(text).is_some()
            || standalone_declare(text)
        {
            sites.insert(line + 1);
        } else if crate::portable_loops::output_only_each(text).is_none() {
            break;
        }
    }
    sites
}

fn standalone_declare(text: &str) -> bool {
    if !text.starts_with("declare ") && !text.starts_with("typeset ") {
        return false;
    }
    let edits = typed_local::edits(text);
    matches!(edits.as_slice(), [edit] if edit.start == 0 && edit.end == text.len())
}

/// Whether the initialized record remains mutable.
#[derive(Clone, Copy)]
pub enum RecordBinding {
    Mutable,
    Readonly,
}

/// Guard before Bash sees an associative assignment; older Bash cannot
/// safely represent records. Use shell-managed version text, not arithmetic.
pub fn guarded_record(name: &str, words: &str, binding: RecordBinding) -> Option<String> {
    if special(name) {
        return None;
    }
    let version = r#"case "${BASH_VERSINFO[0]}.${BASH_VERSINFO[1]}" in (5.[23456789]|5.[123456789][0123456789]*|[6789].*|[123456789][0123456789]*.*) ;; (*) builtin printf '%s\n' 'Bash target: associative records require Bash 5.2 or newer' >&2; builtin exit 2;; esac"#;
    let guard = attribute_guard(name);
    let readonly = match binding {
        RecordBinding::Mutable => String::new(),
        RecordBinding::Readonly => format!(" builtin readonly {name} || builtin exit 2;"),
    };
    Some(format!(
        "{{ {version}; {guard}; builtin declare -A {name} || builtin exit 2; {name}={words} || builtin exit 2;{readonly} }}"
    ))
}

/// Reject shell-managed variables and assignments that affect shell parsing.
pub fn special(name: &str) -> bool {
    crate::portable_prefix::special(name)
        || matches!(
            name,
            "IFS"
                | "PATH"
                | "ENV"
                | "BASH_ENV"
                | "SHELLOPTS"
                | "BASHOPTS"
                | "GLOBIGNORE"
                | "POSIXLY_CORRECT"
                | "OPTERR"
                | "PS0"
                | "PS1"
                | "PS2"
                | "PS3"
                | "PS4"
                | "PROMPT_COMMAND"
                | "CDPATH"
                | "HISTFILE"
        )
}

/// Only an optional access on an actual closed null can fold through the
/// remainder of a property access chain without evaluating a dynamic name.
pub fn optional_null(mut expr: &crate::expression::Expression) -> bool {
    use crate::expression::Expression;
    for _ in 0..64 {
        match expr {
            Expression::Optional(inner) => return matches!(inner.as_ref(), Expression::Null),
            Expression::Member { object, .. } => expr = object,
            Expression::Text(_)
            | Expression::Template(_)
            | Expression::Number(_)
            | Expression::Boolean(_)
            | Expression::Null
            | Expression::Array(_)
            | Expression::Record(_)
            | Expression::Name(_)
            | Expression::Index { .. }
            | Expression::Call { .. }
            | Expression::FunctionCall { .. }
            | Expression::Arrow { .. }
            | Expression::Not(_)
            | Expression::Negate(_)
            | Expression::TypeOf(_)
            | Expression::Conditional { .. }
            | Expression::Binary { .. } => return false,
        }
    }
    false
}
