//! Keys in arithmetic text that gets no more expansion.

use std::borrow::Cow;

use super::brackets::pairs;
use super::key;
use super::names::{can_hold_key, is_associative};
use super::split::replace_keys;
use crate::{Shell, extensions::ShellExtensions};

/// Encodes each key in arithmetic text that gets no more expansion. A key with
/// a quote, a backslash, or an expansion stays, so the parser refuses it.
pub fn encode_keys<'a>(shell: &Shell<impl ShellExtensions>, text: &'a str) -> Cow<'a, str> {
    if !can_hold_key(shell, text) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(encode_expanded(shell, text, &[]))
}

/// Encodes each key in text that an expansion gave. `keys` has the brackets of
/// the keys that are complete, so a quote in them is a part of the key.
pub(super) fn encode_expanded(
    shell: &Shell<impl ShellExtensions>,
    text: &str,
    keys: &[(usize, usize)],
) -> String {
    let brackets = text.match_indices(['[', ']']);
    let outside = |at| !keys.iter().any(|&(open, close)| open < at && at < close);
    let pairs = pairs(brackets.filter(|&(at, _)| outside(at)));
    let is_complete = |at| keys.iter().any(|&(open, _)| open == at);
    let associative = |name: &str| is_associative(shell, name);
    replace_keys(text, pairs, associative, |open, key| {
        if !is_complete(open) && key.contains(['$', '`', '\'', '"', '\\']) {
            return key.to_owned();
        }
        key::encode(key)
    })
}
