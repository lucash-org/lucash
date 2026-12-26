//! Splits arithmetic text that gets no more expansion at the keys of
//! associative arrays.

use super::brackets::pairs;
use super::text::{after, before, last_word};

/// A part of arithmetic text.
#[derive(Clone, Copy)]
pub(super) enum Part<'a> {
    Text(&'a str),
    Key(&'a str),
}

/// Splits text at each key of a name that `is_associative` accepts.
pub(super) fn split(text: &str, is_associative: impl Fn(&str) -> bool) -> Vec<Part<'_>> {
    let (mut parts, mut start) = (vec![], 0);
    for (open, close) in pairs(text.match_indices(['[', ']'])) {
        if open < start || !is_associative(last_word(before(text, open))) {
            continue;
        }
        parts.push(Part::Text(after(before(text, open + 1), start)));
        parts.push(Part::Key(after(before(text, close), open + 1)));
        start = close;
    }
    parts.push(Part::Text(after(text, start)));
    parts
}
