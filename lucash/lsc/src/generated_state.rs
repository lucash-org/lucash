//! The state that the scan of source lines keeps from one line to the next.

use std::collections::VecDeque;

use crate::{
    generated_heredoc::{self, Found, Heredoc, Partial},
    generated_quote::{CaseFrame, Frame, Quote},
    generated_scan::scan_line,
    generated_text::Joins,
};

/// Whether a `time` keyword still takes its options before its command.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum TimeOption {
    /// No `time` keyword waits for its options.
    #[default]
    Done,
    /// A `time` keyword waits for its options and its command.
    Waiting,
}

/// The scan of the source from one line to the next.
pub struct Scan {
    pub(crate) quote: Quote,
    pub(crate) word_start: bool,
    /// Whether the next word at a word start is in command position,
    /// where a reserved word like `case` is a keyword.
    pub(crate) command_start: bool,
    /// The command substitutions and arithmetic that hold the line.
    pub(crate) frames: Vec<Frame>,
    /// The `case` commands of the command substitutions of the frames.
    pub(crate) cases: Vec<CaseFrame>,
    /// The here-document whose body holds the current line.
    heredoc: Option<Heredoc>,
    /// The here-documents whose bodies start after the current line.
    pending: VecDeque<Heredoc>,
    /// The delimiter word that continues on the next line.
    partial: Option<Partial>,
    /// Whether a `time` keyword still takes its options before a command.
    pub(crate) time_option: TimeOption,
    /// Whether a `<` at the end of the last line waits for its second
    /// `<` on the next line.
    pub(crate) split_less: bool,
}

impl Default for Scan {
    fn default() -> Self {
        Self {
            quote: Quote::None,
            word_start: true,
            command_start: true,
            frames: Vec::new(),
            cases: Vec::new(),
            heredoc: None,
            pending: VecDeque::new(),
            partial: None,
            time_option: TimeOption::Done,
            split_less: false,
        }
    }
}

impl Scan {
    /// Returns whether the line is a comment line outside quotes, open
    /// arithmetic, parameter expansions, and here-document bodies, when
    /// no line joins it.
    pub fn is_comment_line(&self, line: &str, joins: Joins) -> bool {
        !joins.is_joined()
            && self.quote == Quote::None
            && !matches!(
                self.frames.last(),
                Some(Frame::Arithmetic { .. } | Frame::Bracket { .. } | Frame::Parameter { .. })
            )
            && line.trim_start().starts_with('#')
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
        let mut start = match self
            .partial
            .take()
            .and_then(|partial| generated_heredoc::continue_heredoc(partial, &letters))
        {
            Some(found) => {
                let Some(next) = self.record_found(found) else {
                    return false;
                };
                next
            }
            None => 0,
        };
        if self.split_less {
            self.split_less = false;
            if let Some(next) = self.read_split(&letters) {
                start = next;
            } else if self.partial.is_some() {
                return false;
            }
        }
        if !joins.is_joined() && start == 0 {
            self.word_start = self.quote == Quote::None;
            self.command_start = self.quote == Quote::None;
        }
        scan_line(self, &letters, start)
    }

    /// Reads the second half of a `<<` operator that a backslash split
    /// from its first `<`, and returns the index after it, or `None`
    /// when the line does not continue one.
    fn read_split(&mut self, letters: &[char]) -> Option<usize> {
        if letters.first() != Some(&'<') {
            return None;
        }
        if letters.get(1) == Some(&'<') {
            self.word_start = true;
            return Some(2);
        }
        let found = generated_heredoc::read_split_heredoc(letters)?;
        self.record_found(found)
    }

    /// Counts an open parenthesis of the command substitution that holds
    /// it.
    pub fn increment_command(&mut self) {
        if let Some(Frame::Command { depth, .. }) = self.frames.last_mut() {
            *depth += 1;
        }
    }

    /// Returns whether the parenthesis closes the command substitution.
    pub fn close_command(&mut self) -> bool {
        let Some(Frame::Command {
            depth, case_base, ..
        }) = self.frames.last().copied()
        else {
            return false;
        };
        if depth > 1 {
            if let Some(Frame::Command { depth: open, .. }) = self.frames.last_mut() {
                *open -= 1;
            }
            return false;
        }
        let Some(Frame::Command { outer, .. }) = self.frames.pop() else {
            return true;
        };
        self.cases.truncate(case_base);
        self.quote = outer;
        self.word_start = false;
        self.command_start = false;
        true
    }

    /// Returns whether the brace closes the top parameter expansion,
    /// restoring the quote that held it.
    pub fn close_parameter(&mut self) -> bool {
        let Some(Frame::Parameter { outer }) = self.frames.last().copied() else {
            return false;
        };
        if self.frames.pop().is_none() {
            return false;
        }
        self.quote = outer;
        self.word_start = false;
        self.command_start = false;
        true
    }

    /// Closes the top backquote command substitution, restoring the
    /// quote that held it.
    pub fn close_backtick(&mut self) -> bool {
        let Some(Frame::Backtick { outer }) = self.frames.last().copied() else {
            return false;
        };
        if self.frames.pop().is_none() {
            return false;
        }
        self.quote = outer;
        self.word_start = false;
        self.command_start = false;
        true
    }

    /// Takes the here-document that a found operator starts and returns
    /// the index after its word, or `None` when the word goes on.
    pub(crate) fn record_found(&mut self, found: Found) -> Option<usize> {
        match found {
            Found::Complete(heredoc, next) => {
                self.pending.push_back(heredoc);
                self.word_start = false;
                self.command_start = false;
                Some(next)
            }
            Found::Partial(partial) => {
                self.partial = Some(partial);
                self.word_start = false;
                self.command_start = false;
                None
            }
        }
    }
}
