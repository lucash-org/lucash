//! The scan of source lines for comments, quotes, and here-documents.

use std::collections::VecDeque;

use crate::generated_text::Joins;

/// The quote that the source is in at a point of a line.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Quote {
    /// Outside quotes.
    #[default]
    None,
    /// In single quotes, where a backslash is a plain character.
    Single,
    /// In double quotes, where a backslash escapes the next character.
    Double,
    /// In ANSI-C quotes, as in `$'…'`, where a backslash escapes the
    /// next character.
    Ansi,
}

/// A here-document whose body starts after the line of its `<<`.
struct Heredoc {
    /// The word that ends the body.
    delimiter: String,
    /// Whether `<<-` ignores tabs before the delimiter and the end.
    strip_tabs: bool,
}

impl Heredoc {
    /// Returns whether the line is the end of the body.
    fn ends(&self, line: &str) -> bool {
        let text = if self.strip_tabs {
            line.trim_start_matches('\t')
        } else {
            line
        };
        text == self.delimiter
    }
}

/// The scan of the source from one line to the next.
pub struct Scan {
    /// The quote at the end of the last line.
    quote: Quote,
    /// Whether the next character can start a word.
    word_start: bool,
    /// The here-document whose body holds the current line.
    heredoc: Option<Heredoc>,
    /// The here-documents whose bodies start after the current line.
    pending: VecDeque<Heredoc>,
}

impl Default for Scan {
    fn default() -> Self {
        Self {
            quote: Quote::None,
            word_start: true,
            heredoc: None,
            pending: VecDeque::new(),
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

    /// Returns whether the line ends the here-document body that holds
    /// it, and moves to the body of the next here-document, if one waits.
    pub fn body_end(&mut self, line: &str, joins: Joins) -> bool {
        let Some(heredoc) = self.heredoc.as_ref() else {
            return false;
        };
        if joins.is_joined() || !heredoc.ends(line) {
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
        if !joins.is_joined() {
            self.word_start = self.quote == Quote::None;
        }
        let letters: Vec<char> = line.chars().collect();
        scan_line(self, &letters)
    }
}

/// The step of the scan of one line.
enum Step {
    /// The next character follows.
    Next,
    /// A comment starts at the character.
    Comment,
    /// The next character to read is at this index.
    After(usize),
}

/// Reads the code on one line, updates the state, and returns `true` if
/// a comment starts on the line.
fn scan_line(state: &mut Scan, letters: &[char]) -> bool {
    let mut index = 0;
    while let Some(letter) = letters.get(index).copied() {
        let step = match state.quote {
            Quote::Single => {
                if letter == '\'' {
                    state.quote = Quote::None;
                }
                state.word_start = false;
                Step::Next
            }
            Quote::Double => read_escaped(state, letters, index, '"'),
            Quote::Ansi => read_escaped(state, letters, index, '\''),
            Quote::None => read_plain(state, letters, index),
        };
        match step {
            Step::Comment => return true,
            Step::Next => index += 1,
            Step::After(next) => index = next,
        }
    }
    false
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
    }
    Step::Next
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
    if letter == '$' && letters.get(index + 1) == Some(&'\'') {
        state.quote = Quote::Ansi;
        state.word_start = false;
        return Step::After(index + 2);
    }
    if is_here_string(letters, index) {
        state.word_start = true;
        return Step::After(index + 3);
    }
    if let Some((heredoc, next)) = read_heredoc(letters, index) {
        state.pending.push_back(heredoc);
        state.word_start = false;
        return Step::After(next);
    }
    read_quote(state, letter);
    state.word_start = is_word_break(letter);
    Step::Next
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

/// Reads a `<<` operator and the word that ends its body, when they
/// start at the index, and returns them with the index after the word.
fn read_heredoc(letters: &[char], index: usize) -> Option<(Heredoc, usize)> {
    if letters.get(index) != Some(&'<') || letters.get(index + 1) != Some(&'<') {
        return None;
    }
    let mut at = index + 2;
    let strip_tabs = letters.get(at) == Some(&'-');
    if strip_tabs {
        at += 1;
    }
    while letters.get(at).is_some_and(|letter| letter.is_whitespace()) {
        at += 1;
    }
    let (delimiter, next) = read_delimiter(letters, at);
    if delimiter.is_empty() {
        return None;
    }
    Some((
        Heredoc {
            delimiter,
            strip_tabs,
        },
        next,
    ))
}

/// Reads a here-document delimiter word, without its quotes and
/// backslashes, and returns it with the index after the word.
fn read_delimiter(letters: &[char], mut at: usize) -> (String, usize) {
    let mut delimiter = String::new();
    while let Some(&letter) = letters.get(at) {
        if is_word_break(letter) {
            break;
        }
        match letter {
            '\'' | '"' => at = read_quoted(letters, at, &mut delimiter),
            '\\' => {
                at += 1;
                if let Some(&escaped) = letters.get(at) {
                    delimiter.push(escaped);
                    at += 1;
                }
            }
            _ => {
                delimiter.push(letter);
                at += 1;
            }
        }
    }
    (delimiter, at)
}

/// Reads a quoted part of a delimiter word at its quote, and returns the
/// index after the closing quote.
fn read_quoted(letters: &[char], at: usize, delimiter: &mut String) -> usize {
    let Some(&quote) = letters.get(at) else {
        return at;
    };
    let mut next = at + 1;
    while let Some(&letter) = letters.get(next) {
        next += 1;
        if letter == quote {
            break;
        }
        delimiter.push(letter);
    }
    next
}
