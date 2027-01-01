//! The source text of a file as bash can join it, for the generated-name
//! check.

use crate::generated_state::Scan;

/// Whether a line joins the next line.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Joins {
    /// The line ends in an odd number of `\`.
    Joined,
    /// The line does not join the next line.
    Separate,
}

impl Joins {
    /// Returns whether the line joins the next line.
    pub const fn is_joined(self) -> bool {
        match self {
            Self::Joined => true,
            Self::Separate => false,
        }
    }
}

/// Returns the text of the source without comment lines, quotes, and
/// backslashes, with each line that ends in an odd number of `\` joined
/// to the next line: `\\` at a line end is one backslash, not a join,
/// and the line and the column of each character of that text.
pub fn joined_text(source: &str) -> (String, Vec<(usize, usize)>) {
    let mut joined = Joined::default();
    let mut scan = Scan::default();
    let mut joins = Joins::Separate;
    for (line, number) in source.lines().zip(1..) {
        if scan.in_body() {
            if scan.body_end(line, joins) {
                joins = Joins::Separate;
                continue;
            }
            joins = if scan.quoted_body() {
                Joins::Separate
            } else {
                joins_line(line)
            };
            joined.line(line, number, joins);
            continue;
        }
        if scan.is_comment_line(line, joins) {
            continue;
        }
        let comment = scan.read_code(line, joins);
        joins = if comment {
            Joins::Separate
        } else {
            joins_line(line)
        };
        joined.line(line, number, joins);
        if !joins.is_joined() {
            scan.start_body();
        }
    }
    (joined.text, joined.places)
}

/// The text of the source without quotes and backslashes, and the line
/// and column of each character of that text.
#[derive(Default)]
struct Joined {
    /// The text of the source.
    text: String,
    /// The line and column of each character of the text.
    places: Vec<(usize, usize)>,
}

impl Joined {
    /// Adds the characters of one line to the text, without its quotes
    /// and backslashes, and joins it to the next line when the line ends
    /// in `\`.
    fn line(&mut self, line: &str, number: usize, joins: Joins) {
        let body = if joins.is_joined() {
            line.strip_suffix('\\').unwrap_or(line)
        } else {
            line
        };
        for (letter, column) in body.chars().zip(1..) {
            if !matches!(letter, '\'' | '"' | '\\') {
                self.text.push(letter);
                self.places.push((number, column));
            }
        }
        if !joins.is_joined() {
            self.text.push('\n');
            self.places.push((number, 0));
        }
    }
}

/// Returns whether a line ends in an odd number of `\`, which joins it
/// to the next line.
fn joins_line(line: &str) -> Joins {
    let backslashes = line
        .chars()
        .rev()
        .take_while(|letter| *letter == '\\')
        .count();
    if backslashes % 2 == 1 {
        Joins::Joined
    } else {
        Joins::Separate
    }
}
