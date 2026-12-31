//! Constant folding of a straight-line declaration prefix, before any shell
//! command, definition, branch, mutable declaration or external effect.

use std::collections::BTreeMap;

use crate::{declaration, expression::Expression, portable_eval, portable_values, tokens};
use brush_parser::Token;

/// The closed folded values of each initial, immutable declaration. No name
/// is propagated beyond this prefix, because Bash has dynamic scope.
pub struct Prefix {
    lines: BTreeMap<usize, Expression>,
    bindings: BTreeMap<String, Expression>,
}

impl Prefix {
    /// The literal tree folded on one declaration line.
    pub fn get(&self, line: usize) -> Option<&Expression> {
        self.lines.get(&line)
    }

    /// Fold a pure array chain over preceding immutable top-level bindings.
    pub fn array_words(&self, expr: &Expression) -> Option<String> {
        let Expression::Array(values) =
            portable_eval::evaluate(expr, &self.bindings, &mut 4096, 0)?
        else {
            return None;
        };
        let words = values
            .iter()
            .map(|value| {
                let Expression::Text(text) = value else {
                    return None;
                };
                (!text.contains(['\0', '\x01', '\x7f'])).then(|| declaration::single_quoted(text))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(words.join(" "))
    }
}

/// Collect the literal prefix and retain bindings for later loop chains only
/// if the emitted program has no dynamic scope or code-loading commands.
pub fn constants(source: &str, bash: &str) -> Prefix {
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
        let Some((_, word)) = portable_values::literal(
            &value,
            decl.type_text(),
            "const",
            crate::portable::RuntimeChecks::Preserve,
        ) else {
            break;
        };
        size = size.saturating_add(word.len());
        if size > 1_048_576 || bindings.len() >= 64 {
            break;
        }
        bindings.insert(decl.name().to_owned(), value.clone());
        lines.insert(line, value);
    }
    if !scope_safe(bash) {
        bindings.clear();
    }
    Prefix { lines, bindings }
}

fn scope_safe(bash: &str) -> bool {
    let Some(list) = tokens::of(bash) else {
        return false;
    };
    !list.iter().enumerate().any(|(index, token)| match token {
        Token::Word(word, _) => matches!(
            word.as_str(),
            "function" | "eval" | "source" | "." | "alias" | "enable" | "trap"
        ),
        Token::Operator(op, _) if op == "(" => {
            matches!(list.get(index + 1), Some(Token::Operator(after, _)) if after == ")")
        }
        Token::Operator(..) => false,
    })
}

/// Names whose shell-managed values cannot be treated as ordinary text.
pub fn special(name: &str) -> bool {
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
