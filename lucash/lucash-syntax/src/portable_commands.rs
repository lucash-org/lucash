//! Command-level helpers for portable Bash static checks: unwrapping
//! `command`/`builtin` prefixes, extracting exported/local/array-write targets.

mod read_array;

pub use read_array::check_read_array;

use brush_parser::ast::{AssignmentName, CommandPrefixOrSuffixItem, SimpleCommand};

use crate::{portable::Error, portable_collisions::Metadata};

/// Unwraps leading `command` or `builtin` prefix words (and their options),
/// unquoting each command name, and returns the effective command name and the
/// suffix index immediately after it. Lookup-only `command -v`/`-V` returns
/// `"command"` so it is not recorded as a function call.
pub fn unwrap_command(command: &SimpleCommand, initial: &str) -> (String, usize) {
    let mut name = decode_word(initial);
    let mut index = 0;
    let items = suffix_slice(command);
    while matches!(name.as_str(), "command" | "builtin") {
        let Some((next, lookup_only)) = next_unwrapped(&name, items, &mut index) else {
            break;
        };
        if lookup_only {
            return (name, index);
        }
        name = next;
    }
    (name, index)
}

fn next_unwrapped(
    name: &str,
    items: &[CommandPrefixOrSuffixItem],
    index: &mut usize,
) -> Option<(String, bool)> {
    let mut end_of_flags = false;
    while let Some(item) = items.get(*index) {
        *index += 1;
        let CommandPrefixOrSuffixItem::Word(word) = item else {
            continue;
        };
        let unquoted = decode_word(&word.value);
        let flag = !end_of_flags && !word.value.contains(['$', '`']);
        if flag && name == "command" && is_short_flag(&unquoted) && unquoted.contains(['v', 'V']) {
            return Some((String::new(), true));
        }
        if flag && unquoted == "--" {
            end_of_flags = true;
            continue;
        }
        if flag && unquoted.starts_with('-') {
            continue;
        }
        return Some((unquoted, false));
    }
    None
}

/// Rejects exporting a declared portable array via `export`, `declare -x`, or
/// `typeset -x`.
pub fn check_export(
    meta: &Metadata,
    command: &SimpleCommand,
    target: (&str, usize),
    line: usize,
) -> Result<(), Error> {
    if !matches!(target.0, "export" | "declare" | "typeset") || meta.array_names.is_empty() {
        return Ok(());
    }
    if exported_targets(command, target.0, target.1)
        .into_iter()
        .any(|(dynamic, name)| dynamic || meta.array_names.contains(&name))
    {
        return Err(Error::at(
            line,
            "exporting an array is not supported by the Bash target",
        ));
    }
    Ok(())
}

/// Returns the variable names declared by `declare` or `readonly` (excluding
/// inspection forms like `-p`, `-f`, `-F`).
pub fn declared_targets(command: &SimpleCommand, start: usize) -> Vec<String> {
    declaration_targets(command, start, &['p', 'f', 'F'])
}

/// Returns the variable names declared locally by `local`, `declare`, or
/// `typeset` (excluding inspection forms like `-p`, `-f`, `-F` and global `-g`).
pub fn local_targets(
    command: &SimpleCommand,
    (name, start): (&str, usize),
    (meta, line): (&Metadata, Option<usize>),
) -> Vec<String> {
    if !matches!(name, "local" | "declare" | "typeset") {
        return Vec::new();
    }
    let mut targets = declaration_targets(command, start, &['p', 'f', 'F', 'g']);
    if let Some(names) = line.and_then(|line| meta.status_lines.get(&line)) {
        targets.extend(names.iter().cloned());
    }
    targets
}

fn declaration_targets(command: &SimpleCommand, start: usize, skip_flags: &[char]) -> Vec<String> {
    let mut targets = Vec::new();
    let mut end_of_flags = false;
    for item in suffix_slice(command).get(start..).unwrap_or_default() {
        match item {
            CommandPrefixOrSuffixItem::Word(word) => {
                let unquoted = decode_word(&word.value);
                if !end_of_flags && unquoted == "--" {
                    end_of_flags = true;
                } else if !end_of_flags && is_short_flag(&unquoted) && unquoted.contains(skip_flags)
                {
                    return Vec::new();
                } else if end_of_flags || !is_short_flag(&unquoted) {
                    targets.push(target_name(&unquoted));
                }
            }
            CommandPrefixOrSuffixItem::AssignmentWord(assignment, _) => {
                let (AssignmentName::VariableName(target)
                | AssignmentName::ArrayElementName(target, _)) = &assignment.name;
                targets.push(target.clone());
            }
            CommandPrefixOrSuffixItem::IoRedirect(_)
            | CommandPrefixOrSuffixItem::ProcessSubstitution(..) => {}
        }
    }
    targets
}

fn exported_targets(
    command: &SimpleCommand,
    command_name: &str,
    start: usize,
) -> Vec<(bool, String)> {
    let mut exporting = command_name == "export";
    let mut skipped = false;
    let mut targets = Vec::new();
    let mut end_of_flags = false;
    for item in suffix_slice(command).get(start..).unwrap_or_default() {
        match item {
            CommandPrefixOrSuffixItem::Word(word) => {
                let unquoted = decode_word(&word.value);
                if !end_of_flags && unquoted == "--" {
                    end_of_flags = true;
                } else if !end_of_flags
                    && is_short_flag(&unquoted)
                    && !word.value.contains(['$', '`'])
                {
                    exporting |= unquoted.contains('x');
                    skipped |= unquoted.contains(['f', 'n', 'p']);
                } else {
                    let dynamic = word.value.contains(['$', '`']) && !word.value.contains('=');
                    targets.push((dynamic, target_name(&unquoted)));
                }
            }
            CommandPrefixOrSuffixItem::AssignmentWord(assignment, _) => {
                let (AssignmentName::VariableName(target)
                | AssignmentName::ArrayElementName(target, _)) = &assignment.name;
                targets.push((false, target.clone()));
            }
            CommandPrefixOrSuffixItem::IoRedirect(_)
            | CommandPrefixOrSuffixItem::ProcessSubstitution(..) => {}
        }
    }
    if exporting && !skipped {
        targets
    } else {
        Vec::new()
    }
}

pub fn suffix_words(command: &SimpleCommand, start: usize) -> Vec<String> {
    suffix_slice(command)
        .get(start..)
        .unwrap_or_default()
        .iter()
        .filter_map(|item| match item {
            CommandPrefixOrSuffixItem::Word(word) => Some(decode_word(&word.value)),
            CommandPrefixOrSuffixItem::AssignmentWord(..)
            | CommandPrefixOrSuffixItem::IoRedirect(_)
            | CommandPrefixOrSuffixItem::ProcessSubstitution(..) => None,
        })
        .collect()
}

fn decode_word(word: &str) -> String {
    word.strip_prefix("$'")
        .and_then(|rest| rest.strip_suffix('\''))
        .map_or_else(|| brush_parser::unquote_str(word), str::to_owned)
}

fn suffix_slice(command: &SimpleCommand) -> &[CommandPrefixOrSuffixItem] {
    command.suffix.as_ref().map_or(&[], |suffix| &suffix.0)
}

fn is_short_flag(word: &str) -> bool {
    word.starts_with('-') && !word.starts_with("--") && word.len() > 1
}

fn target_name(word: &str) -> String {
    word.split_once('=')
        .map_or(word, |(name, _)| name)
        .to_owned()
}
