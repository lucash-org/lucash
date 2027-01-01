//! The scan of source lines for comments, quotes, and here-documents.

use std::collections::VecDeque;

use crate::{
    generated_heredoc::{self, Found, Heredoc, Partial},
    generated_quote::{Frame, Quote, Step},
    generated_text::Joins,
};

/// The scan of the source from one line to the next.
pub struct Scan {
    quote: Quote,
    word_start: bool,
    /// The command substitutions and arithmetic that hold the line.
    frames: Vec<Frame>,
    /// The here-document whose body holds the current line.
    heredoc: Option<Heredoc>,
    /// The here-documents whose bodies start after the current line.
    pending: VecDeque<Heredoc>,
    /// The delimiter word that continues on the next line.
    partial: Option<Partial>,
}

impl Default for Scan {
    fn default() -> Self {
        Self {
            quote: Quote::None,
            word_start: true,
            frames: Vec::new(),
            heredoc: None,
            pending: VecDeque::new(),
            partial: None,
        }
    }
}

impl Scan {
    /// Returns whether the line is a comment line outside quotes and
    /// here-document bodies, when no line joins it.
    pub fn is_comment_line(&self, line: &str, joins: Joins) -> bool {
        !joins.is_joined() && self.quote == Quote::None && line.trim_start().starts_with('#')
    }

    /// Returns whether a here-document body holds the line.
    pub const fn in_body(&self) -> bool {
        self.heredoc.is_some()
    }

    /// Returns whether the here-document body that holds the line stays
    /// literal, so a backslash at a line end does not join the next line.
    pub fn quoted_body(&self) -> bool {
        self.heredoc
            .as_ref()
            .is_some_and(generated_heredoc::Heredoc::is_quoted)
    }

    /// Returns whether the line ends the here-document body that holds
    /// it, and moves to the body of the next here-document, if one waits.
    pub fn body_end(&mut self, line: &str, joins: Joins) -> bool {
        let Some(heredoc) = self.heredoc.as_ref() else {
            return false;
        };
        if joins.is_joined() && !heredoc.is_quoted() {
            return false;
        }
        if !heredoc.ends(line) {
            return false;
        }
        self.heredoc = self.pending.pop_front();
        true
    }

    /// Starts the body of the first here-document that waits, after a
    /// line that does not join the next line.
    pub fn start_body(&mut self) {
        if self.heredoc.is_none() {
            self.heredoc = self.pending.pop_front();
        }
    }

    /// Reads a line of code, updates the state, and returns `true` when
    /// a comment starts on the line.
    pub fn read_code(&mut self, line: &str, joins: Joins) -> bool {
        let letters: Vec<char> = line.chars().collect();
        let mut start = 0;
        if let Some(partial) = self.partial.take()
            && let Some(found) = generated_heredoc::continue_heredoc(partial, &letters)
        {
            match found {
                Found::Complete(heredoc, next) => {
                    self.pending.push_back(heredoc);
                    start = next;
                }
                Found::Partial(next_partial) => {
                    self.partial = Some(next_partial);
                    return false;
                }
            }
        }
        if !joins.is_joined() && start == 0 {
            self.word_start = self.quote == Quote::None;
        }
        scan_line(self, &letters, start)
    }
}

/// Reads the code on one line, updates the state, and returns `true` if
/// a comment starts on the line.
fn scan_line(state: &mut Scan, letters: &[char], mut index: usize) -> bool {
    while let Some(letter) = letters.get(index).copied() {
        let step = if in_arithmetic(state) {
            read_arithmetic(state, letter, index)
        } else {
            match state.quote {
                Quote::Single => read_single(state, letter),
                Quote::Double => read_escaped(state, letters, index, '"'),
                Quote::Ansi => read_escaped(state, letters, index, '\''),
                Quote::None => read_plain(state, letters, index),
            }
        };
        match step {
            Step::Comment => return true,
            Step::Next => index += 1,
            Step::After(next) => index = next,
        }
    }
    false
}

/// Reads a character inside single quotes, where only the closing quote
/// ends the quote.
const fn read_single(state: &mut Scan, letter: char) -> Step {
    if letter == '\'' {
        state.quote = Quote::None;
    }
    state.word_start = false;
    Step::Next
}

/// Returns whether the top frame of the scan is arithmetic.
fn in_arithmetic(state: &Scan) -> bool {
    matches!(state.frames.last(), Some(Frame::Arithmetic { .. }))
}

/// Reads a character in arithmetic, where `<<` is a shift, not a
/// here-document.
fn read_arithmetic(state: &mut Scan, letter: char, index: usize) -> Step {
    let Some(Frame::Arithmetic { depth }) = state.frames.last_mut() else {
        return Step::Next;
    };
    if letter == '(' {
        *depth += 1;
    } else if letter == ')' {
        *depth -= 1;
        if *depth == 0 {
            state.frames.pop();
            state.word_start = false;
            return Step::After(index + 1);
        }
    }
    Step::Next
}

/// Reads a character inside double or ANSI-C quotes, where a backslash
/// escapes the next character, and closes the quote at its end.
fn read_escaped(state: &mut Scan, letters: &[char], index: usize, closing: char) -> Step {
    let Some(&letter) = letters.get(index) else {
        return Step::Next;
    };
    if letter == '\\' {
        return Step::After(index + 2);
    }
    if letter == closing {
        state.quote = Quote::None;
        return Step::Next;
    }
    if closing == '"' && letter == '$' && letters.get(index + 1) == Some(&'(') {
        return start_dollar(state, letters, index);
    }
    Step::Next
}

/// Starts a command substitution or arithmetic expansion at `$(`, when
/// the characters at the index are one.
fn start_dollar(state: &mut Scan, letters: &[char], index: usize) -> Step {
    let outer = state.quote;
    if letters.get(index + 2) == Some(&'(') {
        state.frames.push(Frame::Arithmetic { depth: 2 });
        state.word_start = false;
        return Step::After(index + 3);
    }
    state.frames.push(Frame::Command { depth: 1, outer });
    state.quote = Quote::None;
    state.word_start = true;
    Step::After(index + 2)
}

/// Reads a character outside quotes.
fn read_plain(state: &mut Scan, letters: &[char], index: usize) -> Step {
    let Some(&letter) = letters.get(index) else {
        return Step::Next;
    };
    if letter == '#' && state.word_start {
        return Step::Comment;
    }
    if letter == '\\' {
        if letters.get(index + 1).is_some() {
            state.word_start = false;
            return Step::After(index + 2);
        }
        return Step::Next;
    }
    if letter == '$' && letters.get(index + 1) == Some(&'(') {
        return start_dollar(state, letters, index);
    }
    if letter == '$' && letters.get(index + 1) == Some(&'\'') {
        state.quote = Quote::Ansi;
        state.word_start = false;
        return Step::After(index + 2);
    }
    if letter == '(' {
        increment_command(state);
    }
    if letter == ')' && close_command(state) {
        return Step::After(index + 1);
    }
    if is_here_string(letters, index) {
        state.word_start = true;
        return Step::After(index + 3);
    }
    if let Some(found) = generated_heredoc::read_heredoc(letters, index) {
        return read_heredoc_found(state, letters, found);
    }
    read_quote(state, letter);
    state.word_start = is_word_break(letter);
    Step::Next
}

/// Updates the here-document state for the operator at the index.
fn read_heredoc_found(state: &mut Scan, letters: &[char], found: Found) -> Step {
    match found {
        Found::Complete(heredoc, next) => {
            state.pending.push_back(heredoc);
            state.word_start = false;
            Step::After(next)
        }
        Found::Partial(partial) => {
            state.partial = Some(partial);
            state.word_start = false;
            Step::After(letters.len())
        }
    }
}

/// Counts an open parenthesis of the command substitution that holds it.
fn increment_command(state: &mut Scan) {
    if let Some(Frame::Command { depth, .. }) = state.frames.last_mut() {
        *depth += 1;
    }
}

/// Returns whether the parenthesis closes the command substitution.
fn close_command(state: &mut Scan) -> bool {
    let Some(Frame::Command { depth, .. }) = state.frames.last_mut() else {
        return false;
    };
    if *depth > 1 {
        *depth -= 1;
        return false;
    }
    let Some(Frame::Command { outer, .. }) = state.frames.pop() else {
        return true;
    };
    state.quote = outer;
    state.word_start = false;
    true
}

/// Opens a quote on the character, when it is a quote.
const fn read_quote(state: &mut Scan, letter: char) {
    match letter {
        '\'' => state.quote = Quote::Single,
        '"' => state.quote = Quote::Double,
        _ => {}
    }
}

/// Returns whether the character ends a word outside quotes.
const fn is_word_break(letter: char) -> bool {
    letter.is_whitespace() || matches!(letter, '|' | '&' | ';' | '(' | ')' | '<' | '>')
}

/// Returns whether the characters at the index are the `<<<` operator.
fn is_here_string(letters: &[char], index: usize) -> bool {
    letters.get(index) == Some(&'<')
        && letters.get(index + 1) == Some(&'<')
        && letters.get(index + 2) == Some(&'<')
}
