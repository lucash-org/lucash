//! Arithmetic text for messages and traces.

use std::borrow::Cow;

use super::encode::is_associative;
use super::key::{PREFIX, decode_name};
use super::split::{Part, split};
use crate::{Shell, extensions::ShellExtensions};

/// Returns arithmetic text with the keys as the script has them.
pub(crate) fn plain_text<'a>(shell: &Shell<impl ShellExtensions>, text: &'a str) -> Cow<'a, str> {
    if !text.contains(PREFIX) {
        return Cow::Borrowed(text);
    }
    let parts = split(text, |name| is_associative(shell, name));
    let plain = parts.into_iter().map(|part| match part {
        Part::Key(key) => decode_name(key).unwrap_or_else(|| key.to_owned()),
        Part::Text(text) => text.to_owned(),
    });
    Cow::Owned(plain.collect())
}
