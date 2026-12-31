//! Rejects array-reading builtins (`read -a`, `mapfile`/`readarray`,
//! `printf -v 'name[...]'`) that target a typed scalar variable.

use brush_parser::ast::SimpleCommand;

use super::suffix_words;
use crate::{portable::Error, portable_collisions::Metadata};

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
