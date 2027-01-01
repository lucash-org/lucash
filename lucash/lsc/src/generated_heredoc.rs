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

/// A delimiter word that a backslash at a line end, or a quote that
/// stays open, continues on the next line.
pub struct Partial {
    /// The text of the delimiter so far.
    delimiter: String,
    /// Whether `<<-` ignores tabs before the delimiter and the end.
    strip_tabs: bool,
    /// Whether the word quotes any letter.
    quoted: bool,
    /// The quote that stays open at the end of the last line.
    quote: Option<Quoting>,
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
    read_after_operator(letters, index + 2)
}

/// Reads the rest of a `<<` operator whose first `<` ended the line
/// before, when the line starts with its second `<`.
pub fn read_split_heredoc(letters: &[char]) -> Option<Found> {
    if letters.first() != Some(&'<') {
        return None;
    }
    read_after_operator(letters, 1)
}

/// Reads a here-document from the index after its `<<` operator.
fn read_after_operator(letters: &[char], mut at: usize) -> Option<Found> {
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
            quote: None,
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
/// whether a backslash at a line end or an open quote continues it.
fn read_delimiter(letters: &[char], mut at: usize, mut partial: Partial) -> (Partial, usize, bool) {
    if let Some(quoting) = partial.quote.take() {
        let (next, open) = read_quoted(letters, 0, quoting, &mut partial.delimiter);
        if open {
            partial.quote = Some(quoting);
            return (partial, next, true);
        }
        at = next;
    }
    let (next, continued) = read_delimiter_rest(letters, at, &mut partial);
    (partial, next, continued)
}

/// Reads the rest of a delimiter word after any part that a previous
/// line left open, and returns the index after it and whether it goes
/// on to the next line.
fn read_delimiter_rest(letters: &[char], mut at: usize, partial: &mut Partial) -> (usize, bool) {
    let mut continued = false;
    while let Some(&letter) = letters.get(at) {
        if is_word_break(letter) {
            break;
        }
        match letter {
            '\'' | '"' | '$'
                if letter != '$' || matches!(letters.get(at + 1), Some('\'' | '"')) =>
            {
                let (next, open) = read_quote_part(letters, at, partial);
                at = next;
                if open {
                    continued = true;
                    break;
                }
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
            _ => {
                partial.delimiter.push(letter);
                at += 1;
            }
        }
    }
    (at, continued)
}

/// Returns whether the character ends a delimiter word.
const fn is_word_break(letter: char) -> bool {
    letter.is_whitespace() || matches!(letter, '|' | '&' | ';' | '(' | ')' | '<' | '>')
}

/// The quote of a quoted part of a delimiter word.
#[derive(Clone, Copy)]
enum Quoting {
    /// Single quotes, where a backslash is a plain character.
    Single,
    /// Double quotes, where a backslash escapes `"`, `$`, `` ` ``, and `\`.
    Double,
    /// ANSI-C quotes, as in `$'…'`, whose backslash escapes decode to the
    /// characters they name.
    Ansi,
}

impl Quoting {
    /// Returns whether a backslash escapes the character.
    const fn escapes(self, letter: char) -> bool {
        match self {
            Self::Single => false,
            Self::Double => matches!(letter, '"' | '$' | '`' | '\\'),
            Self::Ansi => true,
        }
    }

    /// Returns whether a backslash at the end of a line continues the
    /// quote on the next line.
    const fn continues(self) -> bool {
        !matches!(self, Self::Single)
    }

    /// Returns the character that closes the quote.
    const fn quote(self) -> char {
        match self {
            Self::Double => '"',
            Self::Single | Self::Ansi => '\'',
        }
    }
}

/// Reads a quoted part of a delimiter word at its quote or `$` form,
/// and returns the index after it and whether the quote stays open on
/// the next line.
fn read_quote_part(letters: &[char], at: usize, partial: &mut Partial) -> (usize, bool) {
    partial.quoted = true;
    let (quoting, open) = match letters.get(at) {
        Some('$') if letters.get(at + 1) == Some(&'\'') => (Quoting::Ansi, at + 1),
        Some('$') => (Quoting::Double, at + 1),
        Some('\'') => (Quoting::Single, at),
        _ => (Quoting::Double, at),
    };
    let (next, stays_open) = read_quoted(letters, open + 1, quoting, &mut partial.delimiter);
    if stays_open {
        partial.quote = Some(quoting);
    }
    (next, stays_open)
}

/// Reads a quoted part of a delimiter word from its first letter, and
/// returns the index after its closing quote and whether the quote
/// stays open on the next line.
fn read_quoted(
    letters: &[char],
    mut next: usize,
    quoting: Quoting,
    delimiter: &mut String,
) -> (usize, bool) {
    if matches!(quoting, Quoting::Ansi) {
        return crate::generated_ansi::read_ansi(letters, next, delimiter);
    }
    let quote = quoting.quote();
    while let Some(&letter) = letters.get(next) {
        next += 1;
        if letter == quote {
            return (next, false);
        }
        if letter == '\\' {
            match letters.get(next) {
                Some(&escaped) if quoting.escapes(escaped) => {
                    delimiter.push(escaped);
                    next += 1;
                    continue;
                }
                None if quoting.continues() => return (next, true),
                _ => {}
            }
        }
        delimiter.push(letter);
    }
    delimiter.push('\n');
    (next, true)
}
