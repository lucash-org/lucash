//! Invalidates text-loop scope hints when an inner loop or declaration shadows a name.

use std::collections::{BTreeMap, BTreeSet};

use brush_parser::Token;

use super::{find_done, find_for};
use crate::{each, for_of, tokens};

pub(super) fn prune(
    (source, bash): (&str, &str),
    list: &[Token],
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
        let Some(shadowed) = shadowed_name(text.trim()) else {
            continue;
        };
        if let Some((for_idx, _)) = find_for(list, line)
            && let Some(end) = find_done(list, for_idx)
            && let Some(before) = bash.get(..end)
        {
            remove_range(map, line + 1, before.lines().count(), &shadowed);
        } else {
            remove_from(map, line, &shadowed);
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

fn shadowed_name(text: &str) -> Option<String> {
    if let Some(head) = for_of::parse(text) {
        return Some(head.name().to_owned());
    }
    if let Some(head) = each::parse(text) {
        return Some(head.name().to_owned());
    }
    if let Some(decl) = crate::declaration::parse(text) {
        return Some(decl.name().to_owned());
    }
    if let Some(local) = crate::typed_local::parse(text) {
        return Some(local.name().to_owned());
    }
    plain_shadow(text)
}

fn plain_shadow(text: &str) -> Option<String> {
    let words = tokens::of(text)?;
    let Token::Word(first, _) = words.first()? else {
        return None;
    };
    if first == "for"
        && let Some(Token::Word(name, _)) = words.get(1)
    {
        return crate::signature::identifier(name).map(str::to_owned);
    }
    if matches!(first.as_str(), "local" | "declare" | "typeset" | "readonly") {
        return words.iter().skip(1).find_map(|token| {
            let Token::Word(word, _) = token else {
                return None;
            };
            let target = word.split_once('=').map_or(word.as_str(), |(name, _)| name);
            (!target.starts_with('-'))
                .then(|| crate::signature::identifier(target))
                .flatten()
                .map(str::to_owned)
        });
    }
    None
}
