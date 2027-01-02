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
    Command {
        depth: usize,
        outer: Quote,
        /// The number of `case` commands of the frames outside this one.
        case_base: usize,
    },
    /// Arithmetic, with the number of open `(`.
    Arithmetic { depth: usize },
    /// The bracket form of arithmetic, as in `$[…]` or an array
    /// subscript, with the number of open `[`.
    Bracket { depth: usize },
    /// A parameter expansion `${…}`, with the quote to return to at `}`.
    Parameter { outer: Quote },
    /// A backquote command substitution, with the quote to return to.
    Backtick { outer: Quote },
}

/// The place of the scan in a `case` command inside a command
/// substitution.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Case {
    /// Between `case` and `in`, where the word is read.
    Word,
    /// In the patterns of the branches.
    Pattern,
    /// In the body of a branch.
    Body,
}

/// A `case` command that the scan is in, with its place and the depth
/// of the command substitution at its `in`.
#[derive(Clone, Copy)]
pub struct CaseFrame {
    /// The place of the scan in the `case` command.
    pub state: Case,
    /// The number of open `(` of the command substitution at `in`.
    pub depth: usize,
    /// Whether the next word starts a pattern, where `esac` would end
    /// the `case` command instead of being a pattern word.
    pub pattern_start: bool,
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
