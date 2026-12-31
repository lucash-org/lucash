//! Arithmetic text for messages and traces.

use std::borrow::Cow;

use super::brackets::pairs;
use super::key::{PREFIX, decode_name};
use super::names::is_associative;
use super::split::replace_keys;
use crate::{Shell, extensions::ShellExtensions};

/// Returns arithmetic text with the keys as the script has them.
pub(crate) fn plain_text<'a>(shell: &Shell<impl ShellExtensions>, text: &'a str) -> Cow<'a, str> {
    if !text.contains(PREFIX) {
        return Cow::Borrowed(text);
    }
    let pairs = pairs(text.match_indices(['[', ']']));
    let associative = |name: &str| is_associative(shell, name);
    Cow::Owned(replace_keys(text, pairs, associative, |_, key| {
        decode_name(key).unwrap_or_else(|| key.to_owned())
    }))
}
