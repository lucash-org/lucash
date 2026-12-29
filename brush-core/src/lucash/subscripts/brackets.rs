//! The brackets of arithmetic text.

use brush_parser::{
    ParserOptions,
    word::{self, WordPiece, WordPieceWithSource},
};

use super::text::{after, before};

/// Returns the positions of each `[` and its `]`, in the order of the `[`.
pub(super) fn pairs<'a>(brackets: impl Iterator<Item = (usize, &'a str)>) -> Vec<(usize, usize)> {
    let (mut opened, mut pairs) = (vec![], vec![]);
    for (at, bracket) in brackets {
        if bracket == "[" {
            opened.push(at);
            continue;
        }
        pairs.extend(opened.pop().map(|open| (open, at)));
    }
    pairs.sort_unstable();
    pairs
}

/// Returns the pairs of brackets that are not in quotes or in an expansion.
/// Text that the parser of words refuses has none.
pub(super) fn unquoted_pairs(text: &str, options: &ParserOptions) -> Vec<(usize, usize)> {
    let pieces = word::parse(text, options).unwrap_or_default();
    let plain = pieces
        .iter()
        .filter(|piece| matches!(piece.piece, WordPiece::Text(_)));
    pairs(plain.flat_map(|piece| brackets_of(text, piece)))
}

fn brackets_of<'a>(
    text: &'a str,
    piece: &WordPieceWithSource,
) -> impl Iterator<Item = (usize, &'a str)> + use<'a> {
    let start = piece.start_index;
    let source = after(before(text, piece.end_index), start);
    let brackets = source.match_indices(['[', ']']);
    brackets.map(move |(at, bracket)| (start + at, bracket))
}
