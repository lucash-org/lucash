//! The states that the scan of a source line moves between.

/// The quote that the source is in at a point of a line.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Quote {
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

/// A command substitution or arithmetic expansion inside the line.
#[derive(Clone, Copy)]
pub enum Frame {
    /// A command substitution, with the number of open `(` and the
    /// quote to return to when its `)` closes it.
    Command { depth: usize, outer: Quote },
    /// Arithmetic, with the number of open `(`.
    Arithmetic { depth: usize },
}

/// The step of the scan of one line.
pub enum Step {
    /// The next character follows.
    Next,
    /// A comment starts at the character.
    Comment,
    /// The next character to read is at this index.
    After(usize),
}
