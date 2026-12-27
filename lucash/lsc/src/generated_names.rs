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
//! stop it. A comment line does not count.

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

/// Returns the text of the source without comment lines, quotes, and
/// backslashes, with each line that ends in an odd number of `\` joined
/// to the next line: `\\` at a line end is one backslash, not a join,
/// and the line and the column of each character of that text.
fn joined_text(source: &str) -> (String, Vec<(usize, usize)>) {
    let mut text = String::new();
    let mut places = Vec::new();
    let mut joins = false;
    for (line, number) in source.lines().zip(1..) {
        if !joins && line.trim_start().starts_with('#') {
            continue;
        }
        let backslashes = line
            .chars()
            .rev()
            .take_while(|letter| *letter == '\\')
            .count();
        joins = backslashes % 2 == 1;
        let body = if joins {
            line.strip_suffix('\\').unwrap_or(line)
        } else {
            line
        };
        for (letter, column) in body.chars().zip(1..) {
            if !matches!(letter, '\'' | '"' | '\\') {
                text.push(letter);
                places.push((number, column));
            }
        }
        if !joins {
            text.push('\n');
            places.push((number, 0));
        }
    }
    (text, places)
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
