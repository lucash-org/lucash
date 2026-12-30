//! Parts of text that never panic at a wrong position.

/// Returns the text from a position to its end.
pub(super) fn after(text: &str, at: usize) -> &str {
    text.get(at..).unwrap_or_default()
}

/// Returns the text before a position.
pub(super) fn before(text: &str, at: usize) -> &str {
    text.get(..at).unwrap_or_default()
}

/// Returns the name or number at the end of the text.
pub(super) fn last_word(text: &str) -> &str {
    let head = text.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_');
    after(text, head.len())
}
