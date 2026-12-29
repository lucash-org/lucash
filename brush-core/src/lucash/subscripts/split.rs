//! The keys of associative arrays in arithmetic text.

use super::text::{after, before, last_word};

/// Replaces each key of a name that `is_associative` accepts. `pairs` has the
/// brackets of the text, and `replace` gets the position of a `[` and the key.
pub(super) fn replace_keys(
    text: &str,
    pairs: Vec<(usize, usize)>,
    is_associative: impl Fn(&str) -> bool,
    replace: impl Fn(usize, &str) -> String,
) -> String {
    let (mut replaced, mut start) = (String::new(), 0);
    for (open, close) in pairs {
        if open < start || !is_associative(last_word(before(text, open))) {
            continue;
        }
        replaced.push_str(after(before(text, open + 1), start));
        replaced.push_str(&replace(open, after(before(text, close), open + 1)));
        start = close;
    }
    replaced.push_str(after(text, start));
    replaced
}
