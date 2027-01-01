//! The strong rule for command names: each word that names a command is
//! plain text, so the command that lsc reads is the command that bash runs.

use std::collections::BTreeSet;

use brush_parser::ast::{CommandPrefixOrSuffixItem, SimpleCommand, Word};

use crate::{
    Diagnostic, expansions,
    strong::{at_word, is_block},
    words,
};

/// Returns an error for the first word that names a command and is not
/// plain text: the first word, and after `builtin`, `command`, or `exec`,
/// each of their options and the command name. The expansion of a `block`
/// parameter alone is allowed as the first word: the runtime checked that
/// it names a function. After `builtin`, `command`, or `exec` it is an
/// error: bash runs a builtin or external command of that name instead of
/// the function, such as `eval`.
pub fn name_error(
    file: &str,
    command: &SimpleCommand,
    blocks: &BTreeSet<&str>,
) -> Option<Diagnostic> {
    if let Some(error) = substitution_error(file, command) {
        return Some(error);
    }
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

/// Returns the first word of a command, then, after `builtin`, `command`,
/// or `exec`, each option and the command name (see [`words::walk`]).
fn name_words(command: &SimpleCommand) -> Vec<&Word> {
    words::walk(command)
        .map(|walk| walk.words)
        .unwrap_or_default()
}

fn is_wrapper(word: &Word) -> bool {
    words::WRAPPERS.contains(&words::literal(word).as_str())
}

/// Returns an error when `builtin`, `command`, or `exec` gets a process
/// substitution before its command name: bash runs the path of the
/// substitution as the command.
fn substitution_error(file: &str, command: &SimpleCommand) -> Option<Diagnostic> {
    let first = command.word_or_name.as_ref()?;
    if !is_wrapper(first) {
        return None;
    }
    let name = words::invocation(command).map(|(name, _arguments)| name);
    for item in command.suffix.iter().flat_map(|suffix| suffix.0.iter()) {
        match item {
            CommandPrefixOrSuffixItem::ProcessSubstitution(..) => {
                let message = format!(
                    "`{}` gets a process substitution as its command name; use a fixed name",
                    first.value
                );
                return at_word(file, first, message);
            }
            CommandPrefixOrSuffixItem::Word(word)
            | CommandPrefixOrSuffixItem::AssignmentWord(_, word)
                if name.is_some_and(|found| std::ptr::eq(found, word)) =>
            {
                return None;
            }
            CommandPrefixOrSuffixItem::Word(_)
            | CommandPrefixOrSuffixItem::AssignmentWord(..)
            | CommandPrefixOrSuffixItem::IoRedirect(_) => {}
        }
    }
    None
}
