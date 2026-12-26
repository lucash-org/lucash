//! Keys in arithmetic text that gets no more expansion.

use std::borrow::Cow;

use super::key;
use super::split::{Part, split};
use super::text::{before, last_word};
use crate::{Shell, extensions::ShellExtensions};

/// Returns whether a name is an associative array.
pub(super) fn is_associative(shell: &Shell<impl ShellExtensions>, name: &str) -> bool {
    let variable = shell.env().get(name);
    variable.is_some_and(|(_, variable)| variable.value().is_associative_array())
}

/// Returns whether arithmetic text can hold a key of an associative array. An
/// expansion or quotes before a `[` can give any name.
pub(crate) fn can_hold_key(shell: &Shell<impl ShellExtensions>, text: &str) -> bool {
    text.match_indices('[').any(|(at, _)| {
        let head = before(text, at);
        let name = last_word(head);
        let start = before(head, head.len() - name.len());
        start.ends_with(['$', '}', ')', ']', '"', '\'', '`']) || is_associative(shell, name)
    })
}

/// Encodes each key in arithmetic text that gets no more expansion. A key with
/// a quote or an expansion stays, so the parser refuses it.
pub fn encode_keys<'a>(shell: &Shell<impl ShellExtensions>, text: &'a str) -> Cow<'a, str> {
    if !can_hold_key(shell, text) {
        return Cow::Borrowed(text);
    }
    let parts = split(text, |name| is_associative(shell, name));
    let encoded = parts.into_iter().map(|part| match part {
        Part::Key(key) if !key.contains(['$', '`', '\'', '"', '\\']) => key::encode(key),
        Part::Key(word) | Part::Text(word) => word.to_owned(),
    });
    Cow::Owned(encoded.collect())
}

/// Encodes each key in text that an expansion gave.
pub(crate) fn encode_expanded(shell: &Shell<impl ShellExtensions>, text: String) -> String {
    if can_hold_key(shell, &text) {
        return encode_keys(shell, &text).into_owned();
    }
    text
}
