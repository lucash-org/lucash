//! The strong rules: each value has a known type, and each command is
//! known before the file runs.

use std::collections::BTreeSet;

use brush_parser::ast::{CommandPrefixOrSuffixItem, SimpleCommand, Word};

use crate::{
    Diagnostic, calls::Found, expansions, forms, scope::Scopes, strict::DECLARATION_COMMANDS, words,
};

/// The names whose type a strong rule needs to know.
pub struct Names<'program> {
    /// Each name that is only a number at a line. Its expansion cannot
    /// split.
    pub numbers: Scopes<'program>,
    /// Each `block` parameter. Its expansion can be a command name.
    pub blocks: BTreeSet<&'program str>,
}

/// Returns the errors of the strong rules in a program.
pub fn check(file: &str, found: &Found<'_>, names: &Names<'_>) -> Vec<Diagnostic> {
    let numbers = &names.numbers;
    let commands = found
        .commands
        .iter()
        .flat_map(|command| command_errors(file, command, names));
    let loops = found
        .loops
        .iter()
        .flat_map(|clause| clause.values.iter().flatten())
        .flat_map(|word| {
            let mut errors = split_errors(file, word, numbers);
            errors.extend(indirect_errors(file, word));
            errors
        });
    let mut errors: Vec<Diagnostic> = commands.chain(loops).collect();
    errors.extend(forms::check(file, found, numbers));
    errors
}

fn command_errors(file: &str, command: &SimpleCommand, names: &Names<'_>) -> Vec<Diagnostic> {
    let numbers = &names.numbers;
    let mut errors: Vec<Diagnostic> = forbidden_command(file, command)
        .into_iter()
        .chain(dynamic_name(file, command, &names.blocks))
        .chain(nameref(file, command))
        .chain(dollar_quoted(file, command))
        .chain(patterned_name(file, command))
        .collect();
    errors.extend(unplain_declaration_words(file, command));
    errors.extend(split_positions(command).flat_map(|word| split_errors(file, word, numbers)));
    errors.extend(command_words(command).flat_map(|word| indirect_errors(file, word)));
    errors
}

/// Returns an error for a command name that comes from an expansion. The
/// expansion of a `block` parameter alone is allowed as the first word:
/// the runtime checked that it names a function. After `builtin` or
/// `command`, bash skips that function and can run a builtin of its name.
fn dynamic_name(
    file: &str,
    command: &SimpleCommand,
    blocks: &BTreeSet<&str>,
) -> Option<Diagnostic> {
    let (name, _) = words::invocation(command)?;
    let first = command
        .word_or_name
        .as_ref()
        .is_some_and(|word| std::ptr::eq(word, name));
    if !expansions::has_expansion(&name.value) || (first && is_block(&name.value, blocks)) {
        return None;
    }
    let message = format!(
        "the command name `{}` comes from an expansion; use a fixed name",
        name.value
    );
    at_word(file, name, message)
}

/// Returns an error for `declare -n`, `local -n`, or `typeset -n`, also in a
/// group of flags such as `-rn`. `export -n` removes the export flag, so it
/// is allowed.
fn nameref(file: &str, command: &SimpleCommand) -> Option<Diagnostic> {
    let (name, arguments) = words::invocation(command)?;
    let keyword = words::literal(name);
    if !["declare", "local", "typeset"].contains(&keyword.as_str()) {
        return None;
    }
    let (flags, text) = arguments
        .map(|word| (word, words::literal(word)))
        .find(|(_word, text)| text.starts_with('-') && text.contains('n'))?;
    let message = format!("`{keyword} {text}` makes an indirect name; use a record");
    at_word(file, flags, message)
}

/// Returns an error for a command name in `$'…'` or `$"…"` quotes. Bash
/// decodes these quotes when the command runs, so `ev$'\x61'l` is `eval`.
fn dollar_quoted(file: &str, command: &SimpleCommand) -> Option<Diagnostic> {
    let (name, _arguments) = words::invocation(command)?;
    if !words::has_dollar_quotes(name) {
        return None;
    }
    let message = format!(
        "the command name `{}` is in `$'…'` or `$\"…\"` quotes; write the name without them",
        name.value
    );
    at_word(file, name, message)
}

/// Returns an error for a command name with a brace expansion or a
/// pattern, such as `ev{a..a}l` or `e?al`: bash expands it before it runs.
fn patterned_name(file: &str, command: &SimpleCommand) -> Option<Diagnostic> {
    let (name, _arguments) = words::invocation(command)?;
    let read_elsewhere = words::has_dollar_quotes(name) || expansions::has_expansion(&name.value);
    if words::is_static(name) || read_elsewhere {
        return None;
    }
    let message = format!(
        "the command name `{}` has a brace or a pattern; write the name as plain text",
        name.value
    );
    at_word(file, name, message)
}

/// The bash commands whose words are options, names, and assignments.
const PLAIN_COMMANDS: [&str; 5] = ["local", "declare", "typeset", "readonly", "export"];

/// Returns an error for each word of a declaration command that is not a
/// plain option, a plain name, or an assignment to a plain name. Bash
/// expands the other words before the command reads them, so
/// `declare -r "$flag" ref` or `local -r "count=a b"` can hide an option or
/// a name from the strong rules.
fn unplain_declaration_words(file: &str, command: &SimpleCommand) -> Vec<Diagnostic> {
    let Some((name, items)) = words::invocation_items(command) else {
        return Vec::new();
    };
    let keyword = words::literal(name);
    if !PLAIN_COMMANDS.contains(&keyword.as_str()) {
        return Vec::new();
    }
    items
        .into_iter()
        .filter_map(|item| match item {
            CommandPrefixOrSuffixItem::Word(word) => Some(word),
            CommandPrefixOrSuffixItem::AssignmentWord(..)
            | CommandPrefixOrSuffixItem::IoRedirect(_)
            | CommandPrefixOrSuffixItem::ProcessSubstitution(..) => None,
        })
        .filter(|word| !is_plain_declaration_word(&word.value))
        .filter_map(|word| {
            let message = format!(
                "`{}` is not a plain option or name of `{keyword}`; write it without quotes, expansions, or patterns",
                word.value
            );
            at_word(file, word, message)
        })
        .collect()
}

/// Returns `true` for `--`, a group of letter options such as `-rx` or
/// `+x`, a variable name, or an assignment to a variable name.
fn is_plain_declaration_word(text: &str) -> bool {
    if text == "--" || is_assignment(text) {
        return true;
    }
    if let Some(flags) = text.strip_prefix(['-', '+']) {
        return !flags.is_empty() && flags.chars().all(|letter| letter.is_ascii_alphabetic());
    }
    is_name(text)
}

fn is_name(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && text
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || letter == '_')
}

/// Returns `true` if a word starts with a variable name and `=` or `+=`,
/// such as `tab=$'\t'`.
fn is_assignment(text: &str) -> bool {
    let Some((target, _value)) = text.split_once('=') else {
        return false;
    };
    let target = target.strip_suffix('+').unwrap_or(target);
    is_name(target.split_once('[').map_or(target, |(name, _index)| name))
}

/// Returns `true` if a word is only the expansion of a block parameter:
/// `"$x"`, `$x`, `"${x}"`, or `${x}`.
pub fn is_block(word: &str, blocks: &BTreeSet<&str>) -> bool {
    let unquoted = word
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .unwrap_or(word);
    let Some(expansion) = unquoted.strip_prefix('$') else {
        return false;
    };
    let name = expansion
        .strip_prefix('{')
        .and_then(|text| text.strip_suffix('}'))
        .unwrap_or(expansion);
    blocks.contains(name)
}

/// Returns the command name, then each word of the prefix and the suffix.
fn command_words(command: &SimpleCommand) -> impl Iterator<Item = &Word> {
    let prefix = command.prefix.iter().flat_map(|prefix| prefix.0.iter());
    let suffix = command.suffix.iter().flat_map(|suffix| suffix.0.iter());
    let words = prefix.chain(suffix).filter_map(|item| match item {
        CommandPrefixOrSuffixItem::Word(word)
        | CommandPrefixOrSuffixItem::AssignmentWord(_, word) => Some(word),
        CommandPrefixOrSuffixItem::IoRedirect(_)
        | CommandPrefixOrSuffixItem::ProcessSubstitution(..) => None,
    });
    command.word_or_name.iter().chain(words)
}

/// Returns an error for each indirect name in a word.
pub fn indirect_errors(file: &str, word: &Word) -> Vec<Diagnostic> {
    expansions::indirect(&word.value)
        .into_iter()
        .filter_map(|text| {
            at_word(
                file,
                word,
                format!("`{text}` is an indirect name; use a record"),
            )
        })
        .collect()
}

fn forbidden_command(file: &str, command: &SimpleCommand) -> Option<Diagnostic> {
    let (name, _) = words::invocation(command)?;
    let message = match words::literal(name).as_str() {
        "eval" => "`eval` is not allowed in a strong file",
        "source" => "`source` is not allowed in a strong file; use import",
        "." => "`.` is not allowed in a strong file; use import",
        "alias" => "`alias` is not allowed in a strong file; use a function",
        _ => return None,
    };
    at_word(file, name, message.to_owned())
}

/// Returns each argument word that bash splits. An assignment word of a
/// declaration command, such as `local x=$y`, does not split.
fn split_positions(command: &SimpleCommand) -> impl Iterator<Item = &Word> {
    let declares = command
        .word_or_name
        .as_ref()
        .is_some_and(|name| DECLARATION_COMMANDS.contains(&name.value.as_str()));
    let items = command.suffix.iter().flat_map(|suffix| suffix.0.iter());
    items.filter_map(move |item| match item {
        CommandPrefixOrSuffixItem::Word(word) => Some(word),
        CommandPrefixOrSuffixItem::AssignmentWord(_assignment, word) => (!declares).then_some(word),
        CommandPrefixOrSuffixItem::IoRedirect(_)
        | CommandPrefixOrSuffixItem::ProcessSubstitution(..) => None,
    })
}

/// Returns an error for each expansion in a word that can split.
pub fn split_errors(file: &str, word: &Word, numbers: &Scopes<'_>) -> Vec<Diagnostic> {
    expansions::splitting(&word.value, &numbers.numbers_at(offset_of(word)))
        .into_iter()
        .filter_map(|text| {
            let message = format!("`{text}` can split into words; put it in double quotes");
            at_word(file, word, message)
        })
        .collect()
}

/// Returns an error at the start of a word.
pub fn at_word(file: &str, word: &Word, message: String) -> Option<Diagnostic> {
    let start = &word.loc.as_ref()?.start;
    Some(Diagnostic::at(file, start.line, start.column, message))
}

#[cfg(test)]
#[path = "strong_names_tests.rs"]
mod names_tests;

#[cfg(test)]
#[path = "scope_tests.rs"]
mod scope_tests;

#[cfg(test)]
#[path = "strong_static_tests.rs"]
mod static_tests;

/// Returns the byte offset of the start of a word.
pub fn offset_of(word: &Word) -> Option<usize> {
    word.loc.as_ref().map(|span| span.start.byte_offset)
}
