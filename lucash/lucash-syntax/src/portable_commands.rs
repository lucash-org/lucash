//! Command-level helpers for portable Bash static checks: unwrapping
//! `command`/`builtin` prefixes, extracting exported/local/read-array targets.

use brush_parser::ast::{AssignmentName, CommandPrefixOrSuffixItem, SimpleCommand};

use crate::{portable::Error, portable_collisions::Metadata};

/// Unwraps leading `command` or `builtin` prefix words (and their options),
/// unquoting each command name, and returns the effective command name and the
/// suffix index immediately after it.
pub fn unwrap_command(command: &SimpleCommand, initial: &str) -> (String, usize) {
    let mut name = brush_parser::unquote_str(initial);
    let mut index = 0;
    let items = suffix_slice(command);
    while matches!(name.as_str(), "command" | "builtin") {
        let mut next_name = None;
        while let Some(item) = items.get(index) {
            index += 1;
            let CommandPrefixOrSuffixItem::Word(word) = item else {
                continue;
            };
            let unquoted = brush_parser::unquote_str(&word.value);
            if unquoted == "--" || unquoted.starts_with('-') {
                continue;
            }
            next_name = Some(unquoted);
            break;
        }
        let Some(unwrapped) = next_name else {
            break;
        };
        name = unwrapped;
    }
    (name, index)
}

/// Rejects exporting a declared portable array via `export`, `declare -x`, or
/// `typeset -x`.
pub fn check_export(
    meta: &Metadata,
    command: &SimpleCommand,
    target: (&str, usize),
    line: usize,
) -> Result<(), Error> {
    if !matches!(target.0, "export" | "declare" | "typeset") {
        return Ok(());
    }
    if exported_targets(command, target.0, target.1)
        .into_iter()
        .any(|name| meta.array_names.contains(&name))
    {
        return Err(Error::at(
            line,
            "exporting an array is not supported by the Bash target",
        ));
    }
    Ok(())
}

/// Rejects `read -a NAME` (including `-ra`) when `NAME` is a typed string
/// variable.
pub fn check_read_array(
    meta: &Metadata,
    command: &SimpleCommand,
    target: (&str, usize),
    line: usize,
) -> Result<(), Error> {
    if target.0 != "read" || meta.scalar_vars.is_empty() {
        return Ok(());
    }
    if read_array_target(command, target.1).is_some_and(|name| meta.scalar_vars.contains(&name)) {
        return Err(Error::at(
            line,
            "reading an array into a typed string variable is not supported by the Bash target",
        ));
    }
    Ok(())
}

/// Returns the variable names declared locally by `local`, `declare`, or
/// `typeset` (excluding inspection forms like `-p`, `-f`, `-F` and global `-g`).
pub fn local_targets(command: &SimpleCommand, name: &str, start: usize) -> Vec<String> {
    if !matches!(name, "local" | "declare" | "typeset") {
        return Vec::new();
    }
    let mut targets = Vec::new();
    let mut end_of_flags = false;
    for item in suffix_slice(command).get(start..).unwrap_or_default() {
        match item {
            CommandPrefixOrSuffixItem::Word(word) => {
                let unquoted = brush_parser::unquote_str(&word.value);
                if !end_of_flags && unquoted == "--" {
                    end_of_flags = true;
                } else if !end_of_flags
                    && is_short_flag(&unquoted)
                    && unquoted.contains(['p', 'f', 'F', 'g'])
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

fn exported_targets(command: &SimpleCommand, command_name: &str, start: usize) -> Vec<String> {
    let mut exporting = command_name == "export";
    let mut skipped = false;
    let mut targets = Vec::new();
    let mut end_of_flags = false;
    for item in suffix_slice(command).get(start..).unwrap_or_default() {
        match item {
            CommandPrefixOrSuffixItem::Word(word) => {
                let unquoted = brush_parser::unquote_str(&word.value);
                if !end_of_flags && unquoted == "--" {
                    end_of_flags = true;
                } else if !end_of_flags && is_short_flag(&unquoted) {
                    exporting |= unquoted.contains('x');
                    skipped |= unquoted.contains(['f', 'n', 'p']);
                } else {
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
    if exporting && !skipped {
        targets
    } else {
        Vec::new()
    }
}

fn read_array_target(command: &SimpleCommand, start: usize) -> Option<String> {
    let mut expect_name = false;
    for item in suffix_slice(command).get(start..).unwrap_or_default() {
        let CommandPrefixOrSuffixItem::Word(word) = item else {
            continue;
        };
        let unquoted = brush_parser::unquote_str(&word.value);
        if expect_name {
            return Some(unquoted);
        }
        if unquoted == "--" {
            break;
        }
        if let Some(flags) = unquoted.strip_prefix('-')
            && !flags.starts_with('-')
            && let Some((_, rest)) = flags.split_once('a')
        {
            if !rest.is_empty() {
                return Some(rest.to_owned());
            }
            expect_name = true;
        }
    }
    None
}

fn suffix_slice(command: &SimpleCommand) -> &[CommandPrefixOrSuffixItem] {
    command
        .suffix
        .as_ref()
        .map_or(&[][..], |suffix| suffix.0.as_slice())
}

fn is_short_flag(word: &str) -> bool {
    word.starts_with('-') && !word.starts_with("--") && word.len() > 1
}

fn target_name(word: &str) -> String {
    word.split_once('=')
        .map_or(word, |(name, _)| name)
        .to_owned()
}
