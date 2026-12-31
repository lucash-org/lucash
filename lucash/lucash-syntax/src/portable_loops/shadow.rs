//! Invalidates text-loop scope hints when an inner loop or declaration shadows a name.

use std::collections::{BTreeMap, BTreeSet};

use brush_parser::Token;

use crate::{each, for_of, signature::identifier, tokens, typed_local};

pub(super) fn prune(
    (source, bash): (&str, &str),
    spans: &BTreeMap<usize, (usize, usize)>,
    text_loops: &BTreeSet<usize>,
    map: &mut BTreeMap<usize, BTreeSet<String>>,
) {
    if map.is_empty() {
        return;
    }
    for (index, text) in source.lines().enumerate() {
        let line = index + 1;
        if text_loops.contains(&line) {
            continue;
        }
        let loop_name = loop_variable(text);
        for shadowed in shadowed_names(text) {
            if loop_name.as_deref() == Some(shadowed.as_str())
                && let Some(&(_, end)) = spans.get(&line)
                && let Some(before) = bash.get(..end)
            {
                remove_range(map, line + 1, before.lines().count(), &shadowed);
            } else {
                remove_from(map, line, &shadowed);
            }
        }
    }
}

fn remove_range(map: &mut BTreeMap<usize, BTreeSet<String>>, start: usize, end: usize, name: &str) {
    for inner in start..=end {
        if let Some(names) = map.get_mut(&inner) {
            names.remove(name);
        }
    }
}

fn remove_from(map: &mut BTreeMap<usize, BTreeSet<String>>, line: usize, name: &str) {
    for (&scope_line, names) in map.iter_mut() {
        if scope_line >= line {
            names.remove(name);
        }
    }
}

fn loop_variable(text: &str) -> Option<String> {
    let words = tokens::of(text)?;
    for (index, token) in words.iter().enumerate() {
        let Token::Word(word, _) = token else {
            continue;
        };
        if tokens::starts_command(tokens::before(&words, index, 1))
            && brush_parser::unquote_str(word) == "for"
            && let Some(Token::Word(name, _)) = words.get(index + 1)
            && let Some(valid) = identifier(name)
        {
            return Some(valid.to_owned());
        }
    }
    None
}

fn shadowed_names(text: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let trimmed = text.trim();
    if let Some(head) = for_of::parse(trimmed) {
        names.insert(head.name().to_owned());
    }
    if let Some(head) = each::parse(trimmed) {
        names.insert(head.name().to_owned());
    }
    if let Some(decl) = crate::declaration::parse(trimmed) {
        names.insert(decl.name().to_owned());
    }
    for edit in typed_local::edits(text) {
        if let Some(slice) = text.get(edit.start..edit.end)
            && let Some(local) = typed_local::parse(slice)
        {
            names.insert(local.name().to_owned());
        }
    }
    collect_plain_shadows(text, &mut names);
    names
}

fn collect_plain_shadows(text: &str, names: &mut BTreeSet<String>) {
    let Some(words) = tokens::of(text) else {
        return;
    };
    for (index, token) in words.iter().enumerate() {
        let Token::Word(word, _) = token else {
            continue;
        };
        if !tokens::starts_command(tokens::before(&words, index, 1)) {
            continue;
        }
        let unquoted = brush_parser::unquote_str(word);
        if unquoted == "for" {
            if let Some(Token::Word(name, _)) = words.get(index + 1)
                && let Some(valid) = identifier(name)
            {
                names.insert(valid.to_owned());
            }
        } else if matches!(
            unquoted.as_str(),
            "local" | "declare" | "typeset" | "readonly"
        ) {
            collect_decl_targets(words.get(index + 1..).unwrap_or_default(), names);
        }
    }
}

fn collect_decl_targets(rest: &[Token], names: &mut BTreeSet<String>) {
    for token in rest {
        let Token::Word(word, _) = token else {
            break;
        };
        let unquoted = brush_parser::unquote_str(word);
        let target = unquoted
            .split_once('=')
            .map_or(unquoted.as_str(), |(name, _)| name);
        if !target.starts_with('-')
            && let Some(valid) = identifier(target)
        {
            names.insert(valid.to_owned());
        }
    }
}
