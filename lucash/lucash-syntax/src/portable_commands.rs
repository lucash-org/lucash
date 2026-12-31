//! Command-level helpers for portable Bash static checks: unwrapping
//! `command`/`builtin` prefixes, extracting exported/local/array-write targets.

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
        let mut next_name = None;
        while let Some(item) = items.get(index) {
            index += 1;
            let CommandPrefixOrSuffixItem::Word(word) = item else {
                continue;
            };
            let unquoted = decode_word(&word.value);
            if name == "command" && is_short_flag(&unquoted) && unquoted.contains(['v', 'V']) {
                return (name, index);
            }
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

/// Rejects `read -a`, `mapfile`/`readarray`, and `printf -v 'name[...]'`
/// targeting a typed string variable.
pub fn check_read_array(
    meta: &Metadata,
    command: &SimpleCommand,
    target: (&str, usize),
    line: usize,
) -> Result<(), Error> {
    if meta.scalar_vars.is_empty() {
        return Ok(());
    }
    let bad = match target.0 {
        "read" => read_array_target(command, target.1),
        "mapfile" | "readarray" => Some(mapfile_target(command, target.1)),
        "printf" => printf_array_target(command, target.1),
        _ => None,
    };
    if bad.is_some_and(|name| meta.scalar_vars.contains(&name)) {
        return Err(Error::at(
            line,
            "reading an array into a typed string variable is not supported by the Bash target",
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

fn exported_targets(command: &SimpleCommand, command_name: &str, start: usize) -> Vec<String> {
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
    let mut skip_next = false;
    let mut expect_array = false;
    for word in suffix_words(command, start) {
        if expect_array {
            return Some(word);
        }
        if skip_next {
            skip_next = false;
            continue;
        }
        if word == "--" {
            break;
        }
        let Some(flags) = word.strip_prefix('-').filter(|flag| !flag.starts_with('-')) else {
            break;
        };
        if let Some(found) = parse_read_flags(flags, &mut skip_next, &mut expect_array) {
            return Some(found);
        }
    }
    None
}

fn parse_read_flags(flags: &str, skip_next: &mut bool, expect_array: &mut bool) -> Option<String> {
    let mut chars = flags.chars();
    while let Some(ch) = chars.next() {
        if ch == 'a' {
            let rest = chars.as_str();
            if !rest.is_empty() {
                return Some(rest.to_owned());
            }
            *expect_array = true;
            return None;
        }
        if matches!(ch, 'd' | 'i' | 'n' | 'N' | 'p' | 't' | 'u') {
            if chars.as_str().is_empty() {
                *skip_next = true;
            }
            return None;
        }
    }
    None
}

fn mapfile_target(command: &SimpleCommand, start: usize) -> String {
    let mut skip_next = false;
    let mut end_of_flags = false;
    for word in suffix_words(command, start) {
        if skip_next {
            skip_next = false;
            continue;
        }
        if !end_of_flags && word == "--" {
            end_of_flags = true;
            continue;
        }
        if !end_of_flags
            && let Some(flags) = word.strip_prefix('-').filter(|flag| !flag.starts_with('-'))
        {
            skip_next = mapfile_takes_next(flags);
            continue;
        }
        return word;
    }
    String::from("MAPFILE")
}

fn mapfile_takes_next(flags: &str) -> bool {
    let mut chars = flags.chars();
    chars
        .find(|ch| matches!(ch, 'd' | 'n' | 'O' | 's' | 'u' | 'C' | 'c'))
        .is_some_and(|_| chars.as_str().is_empty())
}

fn printf_array_target(command: &SimpleCommand, start: usize) -> Option<String> {
    let mut words = suffix_words(command, start).into_iter();
    while let Some(word) = words.next() {
        if word == "--" || !word.starts_with('-') {
            break;
        }
        let target = if word == "-v" {
            words.next()
        } else {
            word.strip_prefix("-v").map(str::to_owned)
        };
        if let Some((base, _)) = target.as_deref().and_then(|name| name.split_once('[')) {
            return Some(base.to_owned());
        }
    }
    None
}

fn suffix_words(command: &SimpleCommand, start: usize) -> Vec<String> {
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
