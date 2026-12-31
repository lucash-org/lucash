//! Wraps portable `for` loops and their attribute guards in a single `{ …; }`
//! compound command so preceding `&&`, `||`, `|`, and `!` operators govern the
//! whole loop rather than only the guard.

use std::collections::{BTreeMap, BTreeSet};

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

/// Lower a pure array chain over an immutable, scope-safe prefix to a
/// quoted Bash word list. No runtime array evaluator is needed.
pub fn fold_chain(
    text: &str,
    lowered: &str,
    prefix: &crate::portable_prefix::Prefix,
    line: usize,
) -> Option<(String, String)> {
    let head = each::parse(text)?;
    let opening = head.loop_opening();
    if !opening.contains("__lucash_values") || !lowered.starts_with(&opening) {
        return None;
    }
    let words = prefix.array_words(&head.receiver_expression()?, line)?;
    let indent = text.strip_suffix(text.trim_start())?;
    let name = head.name();
    let output = format!(
        "{indent}for {name} in {words}; do{}",
        lowered.strip_prefix(&opening)?
    );
    Some((name.to_owned(), output.trim_end_matches('\n').to_owned()))
}

/// A closed single-line iteration whose body contains only an ordinary
/// echo command. The emitted AST is checked independently before publication.
pub fn output_only_each(text: &str) -> Option<crate::each::Each<'_>> {
    let head = each::parse(text)?;
    let body = head.rest().trim_end().strip_suffix('}')?.trim();
    if !head.to_bash().ends_with(" done") || crate::portable_records::special(head.name()) {
        return None;
    }
    let words = tokens::of(body)?;
    if matches!(words.first(), Some(Token::Word(word, _)) if word == "echo")
        && words.iter().all(|token| matches!(token, Token::Word(word, _) if !["$(", "${", "$["].iter().any(|pattern| word.contains(pattern)) && !word.contains('`')))
    {
        Some(head)
    } else {
        None
    }
}

/// Map lines in simple, translated loops over proven immutable text arrays
/// to their text loop variables. Prefix bindings are empty in dynamic scope.
pub fn text_scopes(
    source: &str,
    bash: &str,
    prefix: &crate::portable_prefix::Prefix,
) -> BTreeMap<usize, BTreeSet<String>> {
    let Some(list) = tokens::of(bash) else {
        return BTreeMap::new();
    };
    let mut map = BTreeMap::<usize, BTreeSet<String>>::new();
    for (text, line) in source.lines().zip(1..) {
        let (name, expr) = if let Some(head) = for_of::parse(text) {
            (
                head.name(),
                crate::expression::Expression::Name(head.values().to_owned()),
            )
        } else if let Some(head) = each::parse(text) {
            let Some(expr) = head.receiver_expression() else {
                continue;
            };
            (head.name(), expr)
        } else {
            continue;
        };
        if !prefix.text_array(&expr, line) {
            continue;
        }
        let Some((index, _)) = find_for(&list, line) else {
            continue;
        };
        let Some(end) = find_done(&list, index) else {
            continue;
        };
        let Some(before) = bash.get(..end) else {
            continue;
        };
        let end_line = before.lines().count();
        for inner in line + 1..=end_line {
            map.entry(inner).or_default().insert(name.to_owned());
        }
    }
    map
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
