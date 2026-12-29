//! The names of associative arrays.

use super::text::{before, last_word};
use crate::{Shell, extensions::ShellExtensions, variables::ShellValue};

/// Returns whether a name is an associative array.
pub(super) fn is_associative(shell: &Shell<impl ShellExtensions>, name: &str) -> bool {
    let Some((_, variable)) = shell.env().get(name) else {
        return false;
    };
    match variable.value() {
        ShellValue::Dynamic { .. } => variable.resolve_value(shell).is_associative_array(),
        value => value.is_associative_array(),
    }
}

/// Returns whether arithmetic text can hold a key of an associative array. An
/// expansion or quotes before a `[` can give any name.
pub(crate) fn can_hold_key(shell: &Shell<impl ShellExtensions>, text: &str) -> bool {
    text.match_indices('[').any(|(at, _)| {
        let head = before(text, at);
        let name = last_word(head);
        let start = before(head, head.len() - name.len());
        let special = start.trim_end_matches(['?', '#', '*', '@', '!', '-']);
        special.ends_with('$')
            || start.ends_with(['}', ')', ']', '"', '\'', '`', '\\'])
            || is_associative(shell, name)
    })
}
