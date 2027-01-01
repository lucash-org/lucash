//! The here-documents of a source file and the words that end them.

/// A here-document whose body starts after the line of its `<<`.
pub struct Heredoc {
    /// The word that ends the body.
    delimiter: String,
    /// Whether `<<-` ignores tabs before the delimiter and the end.
    strip_tabs: bool,
    /// Whether the word quotes any letter, so the body stays literal.
    quoted: bool,
}

impl Heredoc {
    /// Returns whether the line is the end of the body.
    pub fn ends(&self, line: &str) -> bool {
        let text = if self.strip_tabs {
            line.trim_start_matches('\t')
        } else {
            line
        };
        text == self.delimiter
    }

    /// Returns whether the body stays literal, with no expansion.
    pub const fn is_quoted(&self) -> bool {
        self.quoted
    }
}

/// A delimiter word that a backslash at a line end continues.
pub struct Partial {
    /// The text of the delimiter so far.
    delimiter: String,
    /// Whether `<<-` ignores tabs before the delimiter and the end.
    strip_tabs: bool,
    /// Whether the word quotes any letter.
    quoted: bool,
}

/// What the scan found at a `<<` operator.
pub enum Found {
    /// The complete here-document and the index after its word.
    Complete(Heredoc, usize),
    /// A here-document whose delimiter word continues on the next line.
    Partial(Partial),
}

/// Reads a `<<` operator and the word that ends its body, when they
/// start at the index.
pub fn read_heredoc(letters: &[char], index: usize) -> Option<Found> {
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
    found(
        letters,
        at,
        Partial {
            delimiter: String::new(),
            strip_tabs,
            quoted: false,
        },
    )
}

/// Reads the rest of a delimiter word that continues on the line.
pub fn continue_heredoc(partial: Partial, letters: &[char]) -> Option<Found> {
    found(letters, 0, partial)
}

/// Reads a delimiter word and returns its here-document, or its part
/// that a trailing backslash continues.
fn found(letters: &[char], at: usize, partial: Partial) -> Option<Found> {
    let (partial, next, continued) = read_delimiter(letters, at, partial);
    if continued {
        return Some(Found::Partial(partial));
    }
    if partial.delimiter.is_empty() {
        return None;
    }
    Some(Found::Complete(
        Heredoc {
            delimiter: partial.delimiter,
            strip_tabs: partial.strip_tabs,
            quoted: partial.quoted,
        },
        next,
    ))
}

/// Reads a here-document delimiter word, without its quotes and
/// backslashes, and returns it with the index after the word and
/// whether a trailing backslash continues it.
fn read_delimiter(letters: &[char], mut at: usize, mut partial: Partial) -> (Partial, usize, bool) {
    let mut continued = false;
    while let Some(&letter) = letters.get(at) {
        if is_word_break(letter) {
            break;
        }
        match letter {
            '\'' | '"' => {
                partial.quoted = true;
                at = read_quoted(letters, at, &mut partial.delimiter);
            }
            '\\' => {
                if let Some(&escaped) = letters.get(at + 1) {
                    partial.quoted = true;
                    partial.delimiter.push(escaped);
                    at += 2;
                } else {
                    continued = true;
                    at += 1;
                    break;
                }
            }
            '$' if matches!(letters.get(at + 1), Some('\'' | '"')) => {
                partial.quoted = true;
                at = read_quoted(letters, at + 1, &mut partial.delimiter);
            }
            _ => {
                partial.delimiter.push(letter);
                at += 1;
            }
        }
    }
    (partial, at, continued)
}

/// Returns whether the character ends a delimiter word.
const fn is_word_break(letter: char) -> bool {
    letter.is_whitespace() || matches!(letter, '|' | '&' | ';' | '(' | ')' | '<' | '>')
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
