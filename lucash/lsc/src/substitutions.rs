//! The strong rules inside command substitutions. The parser keeps the
//! text of `$( … )` as a string, so lsc parses each text by itself.

use std::collections::BTreeSet;

use brush_parser::ast::Word;

use crate::{Diagnostic, calls, expansions, parse, strong, words::all_words};

/// Returns the errors of the strong rules in the text of each command
/// substitution of a program, at any depth. Each error is at the start of
/// the outer word.
pub fn check(file: &str, found: &calls::Found<'_>, names: &strong::Names<'_>) -> Vec<Diagnostic> {
    all_words(found)
        .into_iter()
        .flat_map(|word| word_errors(file, word, names))
        .collect()
}

/// The names of a text keep the scope at the start of the outer word,
/// because lsc parses the text by itself.
fn word_errors(file: &str, word: &Word, names: &strong::Names<'_>) -> Vec<Diagnostic> {
    let Some(start) = word.loc.as_ref().map(|span| &span.start) else {
        return Vec::new();
    };
    let inner = strong::Names {
        numbers: names.numbers.at(Some(start.byte_offset)),
        blocks: names.blocks.clone(),
    };
    expansions::substitutions(&word.value)
        .iter()
        .flat_map(|text| text_errors(file, text, &inner))
        .map(|diagnostic| diagnostic.moved_to(start.line, start.column))
        .collect()
}

/// Checks a text with the names of its outer word, without each name that
/// the text declares itself.
fn text_errors(file: &str, text: &str, names: &strong::Names<'_>) -> Vec<Diagnostic> {
    let Ok(program) = parse(text) else {
        return Vec::new();
    };
    let found = calls::walk(&program);
    let declared: BTreeSet<&str> =
        crate::numbers::declarations(&found, &[], &crate::aliases::Aliases::default())
            .iter()
            .map(|declaration| declaration.name)
            .collect();
    let inner = strong::Names {
        numbers: names.numbers.without(&declared),
        blocks: names.blocks.clone(),
    };
    let mut errors = strong::check(file, &found, &inner);
    errors.extend(check(file, &found, &inner));
    errors
}
