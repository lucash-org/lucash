//! The names of the code that lucash makes.
//!
//! lsc trusts the code that the translation writes, such as a call of
//! `__lucash_type` after a bash declaration. A strict or strong file cannot
//! write these names itself, so that it cannot look like that code.

use crate::Diagnostic;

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

/// Returns an error for each generated name in the source of a file. A
/// comment line does not count.
pub fn check(file: &str, source: &str) -> Vec<Diagnostic> {
    source
        .lines()
        .zip(1..)
        .filter(|(line, _number)| !line.trim_start().starts_with('#'))
        .flat_map(|(line, number)| {
            names_in(line).into_iter().map(move |(column, name)| {
                let message = format!(
                    "`{name}` belongs to the code that lucash makes; a strict or strong file cannot use it"
                );
                Diagnostic::at(file, number, column, message)
            })
        })
        .collect()
}

/// Returns the column and the text of each generated name on a line.
fn names_in(line: &str) -> Vec<(usize, &str)> {
    line.match_indices("__lucash_")
        .filter_map(|(start, _prefix)| {
            let before = line.get(..start)?;
            if before.chars().last().is_some_and(is_name_character) {
                return None;
            }
            let rest = line.get(start..)?;
            let end = rest
                .find(|letter: char| !is_name_character(letter))
                .unwrap_or(rest.len());
            let name = rest.get(..end)?;
            is_generated(name).then(|| (before.chars().count() + 1, name))
        })
        .collect()
}

fn is_generated(name: &str) -> bool {
    NAMES.contains(&name) || PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

const fn is_name_character(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || letter == '_'
}
