//! Uses the existing Bash parser to inspect executable command substitutions, not quoted data.

use crate::{calls, expansions, parse, words};

const MAX_DEPTH: usize = 32;
const MAX_BYTES: usize = 16 * 1024 * 1024;

pub(super) fn any(text: &str, mut predicate: impl FnMut(&str) -> bool) -> bool {
    let mut pending: Vec<_> = substitutions(text)
        .into_iter()
        .map(|source| (source, 1))
        .collect();
    let mut remaining = MAX_BYTES;
    while let Some((source, depth)) = pending.pop() {
        if depth > MAX_DEPTH || source.len() > remaining {
            return true;
        }
        remaining = remaining.saturating_sub(source.len());
        if predicate(&source) {
            return true;
        }
        pending.extend(
            substitutions(&source)
                .into_iter()
                .map(|child| (child, depth + 1)),
        );
    }
    false
}

fn substitutions(text: &str) -> Vec<String> {
    if !text.contains("$(") && !text.contains('`') {
        return Vec::new();
    }
    let Ok(program) = parse(text) else {
        return Vec::new();
    };
    let found = calls::walk(&program);
    words::all_words(&found)
        .into_iter()
        .flat_map(|word| expansions::substitutions(&word.value))
        .collect()
}
