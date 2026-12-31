//! Constant folding of a straight-line declaration prefix, before any shell
//! command, definition, branch, mutable declaration or external effect.

use std::collections::BTreeMap;

use crate::{declaration, expression::Expression, portable_eval, portable_values};

/// The closed folded values of each initial, immutable declaration. No name
/// is propagated beyond this prefix, because Bash has dynamic scope.
pub fn constants(source: &str) -> BTreeMap<usize, Expression> {
    let mut bindings = BTreeMap::new();
    let mut lines = BTreeMap::new();
    let mut budget = 4096;
    let mut size = 0usize;
    for (text, line) in source.lines().zip(1..) {
        let text = text.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let Some(decl) = declaration::parse(text) else {
            break;
        };
        if !decl.is_const() || special(decl.name()) || bindings.contains_key(decl.name()) {
            break;
        }
        let Some(expr) = decl.expression() else {
            break;
        };
        let Some(value) = portable_eval::evaluate(&expr, &bindings, &mut budget, 0) else {
            break;
        };
        let Some((_, word)) = portable_values::literal(&value, decl.type_text(), "const") else {
            break;
        };
        size = size.saturating_add(word.len());
        if size > 1_048_576 || bindings.len() >= 64 {
            break;
        }
        bindings.insert(decl.name().to_owned(), value.clone());
        lines.insert(line, value);
    }
    lines
}

fn special(name: &str) -> bool {
    name.starts_with("BASH_")
        || matches!(
            name,
            "_" | "RANDOM"
                | "SRANDOM"
                | "SECONDS"
                | "LINENO"
                | "FUNCNAME"
                | "GROUPS"
                | "DIRSTACK"
                | "PIPESTATUS"
                | "OPTIND"
                | "EUID"
                | "UID"
                | "PPID"
                | "SHLVL"
                | "PWD"
                | "OLDPWD"
                | "EPOCHSECONDS"
                | "EPOCHREALTIME"
                | "SHELLOPTS"
        )
}
