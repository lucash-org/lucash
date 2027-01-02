//! The names of the code that lucash makes.
//!
//! lsc trusts the code that the translation writes, such as a call of
//! `__lucash_type` after a bash declaration. A strict or strong file cannot
//! write these names itself, so that it cannot look like that code.
//!
//! The check reads the source as bash can join it: it joins a line that
//! ends in `\` with the next line, and it removes each quote and each
//! backslash. Thus `'__lucash_'type`, `__lucash_\` with `type` on the next
//! line, and a name in quotes inside `"$( … )"` count. The check needs no
//! bash tokens, so lucash forms that bash cannot split into words do not
//! stop it. A comment line outside quotes and heredocs does not count, and
//! a `\` inside a comment does not join the next line.

use crate::{Diagnostic, generated_text::joined_text};

/// The commands that the translation writes.
const NAMES: [&str; 13] = [
    "__lucash_type",
    "__lucash_type_alias",
    "__lucash_declare",
    "__lucash_check_argument",
    "__lucash_signature_define",
    "__lucash_require",
    "__lucash_ensure",
    "__lucash_run_body",
    "__lucash_condition",
    "__lucash_values",
    "__lucash_import",
    "__lucash_export",
    "__lucash_needs",
];

/// The starts of the names that the translation makes for one variable,
/// one function body, or one block.
const PREFIXES: [&str; 3] = ["__lucash_value_", "__lucash_body_", "__lucash_block_"];

/// Returns an error for each generated name in the source of a file, at
/// the first letter of the name.
pub fn check(file: &str, source: &str) -> Vec<Diagnostic> {
    let (text, places) = joined_text(source);
    text.match_indices("__lucash_")
        .filter_map(|(start, _prefix)| {
            let before = text.get(..start)?;
            if before.chars().last().is_some_and(is_name_character) {
                return None;
            }
            let rest = text.get(start..)?;
            let end = rest
                .find(|letter: char| !is_name_character(letter))
                .unwrap_or(rest.len());
            let name = rest.get(..end)?;
            let (line, column) = *places.get(before.chars().count())?;
            is_generated(name).then(|| error(file, line, column, name))
        })
        .collect()
}

fn error(file: &str, line: usize, column: usize, name: &str) -> Diagnostic {
    let message = format!(
        "`{name}` belongs to the code that lucash makes; a strict or strong file cannot use it"
    );
    Diagnostic::at(file, line, column, message)
}

fn is_generated(name: &str) -> bool {
    NAMES.contains(&name) || PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

const fn is_name_character(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || letter == '_'
}
