//! Wraps portable `for` loops and their attribute guards in a single `{ …; }`
//! compound command so preceding `&&`, `||`, `|`, and `!` operators govern the
//! whole loop rather than only the guard.

use std::collections::BTreeMap;

use brush_parser::Token;

use crate::{each, for_of, portable::Error, portable_values::attribute_guard, tokens};

/// Rewrites a portable `for … of` or `.each` loop line to use Bash 3.2-safe
/// empty-array expansion and returns the loop variable name to guard.
pub fn rewrite_line(text: &str, lowered: &str) -> Option<(String, String)> {
    let (name, values) = if let Some(loop_head) = for_of::parse(text) {
        (loop_head.name(), loop_head.values())
    } else {
        let loop_head = each::parse(text)?;
        (loop_head.name(), loop_head.values())
    };
    let needle = format!("for {name} in \"${{{values}[@]}}\"");
    if !lowered.contains(&needle) {
        return None;
    }
    let replacement = format!("for {name} in ${{{values}[@]+\"${{{values}[@]}}\"}}");
    Some((name.to_owned(), lowered.replacen(&needle, &replacement, 1)))
}

/// Wraps each guarded loop line from `for` through its matching `done` inside
/// `{ guard; for … done; }`. Preserves line numbers.
pub fn wrap(bash: &str, loops: &BTreeMap<usize, String>) -> Result<String, Error> {
    if loops.is_empty() {
        return Ok(bash.to_owned());
    }
    let Some(list) = tokens::of(bash) else {
        return Err(Error::at(
            1,
            "generated loop could not be tokenized for the Bash target",
        ));
    };
    let mut edits = Vec::with_capacity(loops.len() * 2);
    for (&line, name) in loops {
        let (for_index, for_start) = find_for(&list, line).ok_or_else(|| {
            Error::at(line, "loop header could not be guarded for the Bash target")
        })?;
        let done_end = find_done(&list, for_index)
            .ok_or_else(|| Error::at(line, "loop end could not be matched for the Bash target"))?;
        let guard = attribute_guard(name);
        edits.push((for_start, format!("{{ {guard}; ")));
        edits.push((done_end, String::from("; }")));
    }
    edits.sort_by_key(|(offset, _)| *offset);
    Ok(apply_insertions(bash, &edits))
}

fn find_for(list: &[Token], line: usize) -> Option<(usize, usize)> {
    list.iter().enumerate().find_map(|(index, token)| {
        let Token::Word(word, span) = token else {
            return None;
        };
        (span.start.line == line && word == "for").then_some((index, span.start.byte_offset))
    })
}

fn find_done(list: &[Token], for_index: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for index in (for_index + 1)..list.len() {
        let Some(Token::Word(word, span)) = list.get(index) else {
            continue;
        };
        if !tokens::starts_command(tokens::before(list, index, 1)) || next_is_rparen(list, index) {
            continue;
        }
        if word == "do" {
            depth += 1;
        } else if word == "done" && depth > 0 {
            depth -= 1;
            if depth == 0 {
                return Some(span.end.byte_offset);
            }
        }
    }
    None
}

fn next_is_rparen(list: &[Token], index: usize) -> bool {
    matches!(
        list.get(index + 1),
        Some(Token::Operator(operator, _)) if operator == ")"
    )
}

fn apply_insertions(text: &str, edits: &[(usize, String)]) -> String {
    let mut result = String::with_capacity(text.len() + edits.len() * 64);
    let mut position = 0;
    for (offset, insertion) in edits {
        result.push_str(text.get(position..*offset).unwrap_or_default());
        result.push_str(insertion);
        position = *offset;
    }
    result.push_str(text.get(position..).unwrap_or_default());
    result
}
