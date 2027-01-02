//! The scan of a line outside quotes.

use crate::{
    generated_case::{read_case_word, read_plain_case_end, start_pattern_word},
    generated_heredoc::{self, Found},
    generated_quote::{Frame, Quote, Step},
    generated_scan::{is_word, is_word_break, read_backtick, read_quote, start_dollar},
    generated_state::{Scan, TimeOption},
};

/// Reads a character outside quotes.
pub fn read_plain(state: &mut Scan, letters: &[char], index: usize) -> Step {
    let Some(&letter) = letters.get(index) else {
        return Step::Next;
    };
    if letter == '#' && state.word_start {
        return Step::Comment;
    }
    if letter == '`' {
        start_pattern_word(state);
        return read_backtick(state);
    }
    if letter == '[' && !state.word_start {
        start_pattern_word(state);
        state.frames.push(Frame::Bracket { depth: 1 });
        state.word_start = false;
        state.command_start = false;
        return Step::After(index + 1);
    }
    if let Some(step) = read_plain_word(state, letters, index) {
        return step;
    }
    if let Some(step) = read_plain_operator(state, letters, index) {
        return step;
    }
    read_quote(state, letter);
    state.word_start = is_word_break(letter);
    if state.word_start {
        if matches!(letter, ';' | '&' | '|' | '(') {
            state.command_start = true;
        } else if matches!(letter, ')' | '<' | '>') {
            state.command_start = false;
        }
    } else {
        start_pattern_word(state);
        state.command_start = false;
    }
    Step::Next
}

/// Reads a backslash, a `$` form, or a word at a word start outside
/// quotes.
fn read_plain_word(state: &mut Scan, letters: &[char], index: usize) -> Option<Step> {
    if let Some(step) = read_plain_word_start(state, letters, index) {
        return Some(step);
    }
    if let Some(step) = read_plain_escape(state, letters, index) {
        return Some(step);
    }
    read_plain_dollar(state, letters, index)
}

/// Reads a backslash outside quotes, and skips the character it escapes.
fn read_plain_escape(state: &mut Scan, letters: &[char], index: usize) -> Option<Step> {
    if letters.get(index) != Some(&'\\') {
        return None;
    }
    if letters.get(index + 1).is_some() {
        start_pattern_word(state);
        state.word_start = false;
        state.command_start = false;
        return Some(Step::After(index + 2));
    }
    Some(Step::Next)
}

/// Reads a `$(`, `$'`, `${`, or `$[` form outside quotes.
fn read_plain_dollar(state: &mut Scan, letters: &[char], index: usize) -> Option<Step> {
    if letters.get(index) != Some(&'$') {
        return None;
    }
    match letters.get(index + 1).copied() {
        Some('(') => {
            start_pattern_word(state);
            return Some(start_dollar(state, letters, index));
        }
        Some('\'') => {
            start_pattern_word(state);
            state.quote = Quote::Ansi;
            state.word_start = false;
            state.command_start = false;
            return Some(Step::After(index + 2));
        }
        Some('{') => {
            start_pattern_word(state);
            state.frames.push(Frame::Parameter { outer: Quote::None });
            state.word_start = false;
            state.command_start = false;
            return Some(Step::After(index + 2));
        }
        Some('[') => {
            start_pattern_word(state);
            state.frames.push(Frame::Bracket { depth: 1 });
            state.word_start = false;
            state.command_start = false;
            return Some(Step::After(index + 2));
        }
        _ => {}
    }
    None
}

/// The reserved words that a command follows, and that keep the next
/// word in command position.
const KEYWORDS: [&str; 11] = [
    "!", "{", "coproc", "do", "else", "elif", "if", "then", "time", "until", "while",
];

/// Reads a reserved word that a command follows at a word start in
/// command position, and keeps the next word in command position.
fn read_command_keyword(state: &mut Scan, letters: &[char], index: usize) -> Option<Step> {
    if !state.command_start {
        return None;
    }
    for keyword in KEYWORDS {
        if is_word(letters, index, keyword) {
            start_pattern_word(state);
            state.word_start = false;
            state.time_option = if keyword == "time" {
                TimeOption::Waiting
            } else {
                TimeOption::Done
            };
            return Some(Step::After(index + keyword.len()));
        }
    }
    None
}

/// Reads an option of a `time` keyword before its command, and keeps
/// the next word in command position.
fn read_time_option(state: &mut Scan, letters: &[char], index: usize) -> Option<Step> {
    let option = ["-p", "--"]
        .into_iter()
        .find(|option| is_word(letters, index, option))?;
    start_pattern_word(state);
    state.word_start = false;
    state.command_start = true;
    state.time_option = TimeOption::Waiting;
    Some(Step::After(index + option.len()))
}

/// Reads a `case` keyword, a reserved word that a command follows, or
/// the `((` of an arithmetic command at a word start outside quotes.
fn read_plain_word_start(state: &mut Scan, letters: &[char], index: usize) -> Option<Step> {
    if !state.word_start {
        return None;
    }
    if state.time_option == TimeOption::Waiting {
        state.time_option = TimeOption::Done;
        if let Some(step) = read_time_option(state, letters, index) {
            return Some(step);
        }
    }
    if let Some(step) = read_case_word(state, letters, index) {
        return Some(step);
    }
    if let Some(step) = read_command_keyword(state, letters, index) {
        return Some(step);
    }
    if letters.get(index) == Some(&'(') && letters.get(index + 1) == Some(&'(') {
        start_pattern_word(state);
        state.frames.push(Frame::Arithmetic { depth: 2 });
        state.word_start = false;
        state.command_start = false;
        return Some(Step::After(index + 2));
    }
    None
}

/// Reads an operator or parenthesis outside quotes.
fn read_plain_operator(state: &mut Scan, letters: &[char], index: usize) -> Option<Step> {
    if let Some(step) = read_plain_paren(state, letters, index) {
        return Some(step);
    }
    if let Some(step) = read_plain_case_end(state, letters, index) {
        return Some(step);
    }
    read_plain_redirect(state, letters, index)
}

/// Reads a parenthesis outside quotes, when the character is one.
fn read_plain_paren(state: &mut Scan, letters: &[char], index: usize) -> Option<Step> {
    use crate::generated_case::{read_close_paren, read_open_paren};

    match letters.get(index).copied() {
        Some('(') => read_open_paren(state),
        Some(')') => read_close_paren(state, index),
        _ => None,
    }
}

/// Reads a here-string, a `<` continued onto the next line, or a
/// here-document operator at the index.
fn read_plain_redirect(state: &mut Scan, letters: &[char], index: usize) -> Option<Step> {
    if is_here_string(letters, index) {
        state.word_start = true;
        return Some(Step::After(index + 3));
    }
    if read_split_less(state, letters, index) {
        return Some(Step::After(index + 2));
    }
    let found = generated_heredoc::read_heredoc(letters, index)?;
    Some(read_heredoc_found(state, letters, found))
}

/// Starts a `<` at the end of the line that a backslash continues, so
/// that a `<` on the next line makes it a here-document operator.
fn read_split_less(state: &mut Scan, letters: &[char], index: usize) -> bool {
    if letters.get(index) != Some(&'<')
        || letters.get(index + 1) != Some(&'\\')
        || index + 2 != letters.len()
    {
        return false;
    }
    state.split_less = true;
    state.word_start = true;
    true
}

/// Updates the here-document state for the operator at the index.
fn read_heredoc_found(state: &mut Scan, letters: &[char], found: Found) -> Step {
    state
        .record_found(found)
        .map_or(Step::After(letters.len()), Step::After)
}

/// Returns whether the characters at the index are the `<<<` operator.
fn is_here_string(letters: &[char], index: usize) -> bool {
    letters.get(index) == Some(&'<')
        && letters.get(index + 1) == Some(&'<')
        && letters.get(index + 2) == Some(&'<')
}
