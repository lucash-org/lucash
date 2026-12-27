//! The strong rule for command names: each word that names a command is
//! plain text, so the command that lsc reads is the command that bash runs.

use std::collections::BTreeSet;

use brush_parser::ast::{SimpleCommand, Word};

use crate::{
    Diagnostic, expansions,
    strong::{at_word, is_block},
    words,
};

/// Returns an error for the first word that names a command and is not
/// plain text: the first word, and after `builtin` or `command`, each of
/// their options and the command name. The expansion of a `block`
/// parameter alone is allowed as the first word: the runtime checked that
/// it names a function. After `builtin` or `command`, bash skips that
/// function and can run a builtin of the same name.
pub fn name_error(
    file: &str,
    command: &SimpleCommand,
    blocks: &BTreeSet<&str>,
) -> Option<Diagnostic> {
    let names = name_words(command);
    if let [only] = names.as_slice()
        && is_block(&only.value, blocks)
    {
        return None;
    }
    let word = names.into_iter().find(|word| !words::is_plain(word))?;
    let message = if expansions::has_expansion(&word.value) {
        format!(
            "the command name `{}` comes from an expansion; use a fixed name",
            word.value
        )
    } else {
        format!(
            "the command name `{}` is not plain text; use only letters, digits, and `_ . / + : @ % , -`, or a path that starts with `~/`",
            word.value
        )
    };
    at_word(file, word, message)
}

/// Returns the first word of a command, then, after `builtin` or
/// `command`, each option and the command name.
fn name_words(command: &SimpleCommand) -> Vec<&Word> {
    let Some(first) = command.word_or_name.as_ref() else {
        return Vec::new();
    };
    let mut names = vec![first];
    let Some((name, _arguments)) = words::invocation(command) else {
        return names;
    };
    if !std::ptr::eq(first, name) {
        names.extend(words::arguments(command).take_while(|word| !std::ptr::eq(*word, name)));
        names.push(name);
    }
    names
}
