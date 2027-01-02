//! Tests for the delimiter words of here-documents.

use crate::generated_heredoc::{Found, read_heredoc};

#[test]
fn an_ansi_quoted_delimiter_decodes_its_escapes() {
    for delimiter in ["$'A\\x42z'", "$'A\\102z'", "$'A\\u0042z'"] {
        let letters: Vec<char> = format!("<<{delimiter}").chars().collect();
        let ends = if let Some(Found::Complete(heredoc, _)) = read_heredoc(&letters, 0) {
            heredoc.ends("ABz")
        } else {
            false
        };
        assert!(ends, "{delimiter}");
    }
}

#[test]
fn an_ansi_quoted_delimiter_keeps_an_unknown_escape() {
    let letters: Vec<char> = "<<$'A\\qz'".chars().collect();
    let ends = if let Some(Found::Complete(heredoc, _)) = read_heredoc(&letters, 0) {
        heredoc.ends("A\\qz")
    } else {
        false
    };
    assert!(ends);
}
