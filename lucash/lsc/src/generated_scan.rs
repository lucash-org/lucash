//! The scan of source lines for comments, quotes, and here-documents.

use crate::{
    generated_plain::read_plain,
    generated_quote::{Frame, Quote, Step},
    generated_state::Scan,
};

/// Reads the code on one line, updates the state, and returns `true` if
/// a comment starts on the line.
pub fn scan_line(state: &mut Scan, letters: &[char], mut index: usize) -> bool {
    while let Some(letter) = letters.get(index).copied() {
        let step = if in_arithmetic(state) {
            read_arithmetic(state, letter, index)
        } else if state.quote == Quote::None
            && matches!(state.frames.last(), Some(Frame::Parameter { .. }))
        {
            read_parameter(state, letters, index)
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
    matches!(
        state.frames.last(),
        Some(Frame::Arithmetic { .. } | Frame::Bracket { .. })
    )
}

/// Reads a character in arithmetic, where `<<` is a shift, not a
/// here-document, until its closing `)` or `]`.
fn read_arithmetic(state: &mut Scan, letter: char, index: usize) -> Step {
    if let Some(Frame::Bracket { depth }) = state.frames.last_mut() {
        if letter == '[' {
            *depth += 1;
        } else if letter == ']' {
            if *depth > 1 {
                *depth -= 1;
                return Step::Next;
            }
            state.frames.pop();
            state.word_start = false;
            return Step::After(index + 1);
        }
        return Step::Next;
    }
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

/// Reads a character in the word of a parameter expansion, where `#`,
/// `<<`, and other operators are plain word text, and quotes and
/// substitutions of the word are its own.
fn read_parameter(state: &mut Scan, letters: &[char], index: usize) -> Step {
    let Some(&letter) = letters.get(index) else {
        return Step::Next;
    };
    if letter == '\\' {
        return if letters.get(index + 1).is_some() {
            Step::After(index + 2)
        } else {
            Step::Next
        };
    }
    match letter {
        '\'' => state.quote = Quote::Single,
        '"' => state.quote = Quote::Double,
        '`' => return read_backtick(state),
        '$' => match letters.get(index + 1).copied() {
            Some('(') => return start_dollar(state, letters, index),
            Some('{') => {
                state.frames.push(Frame::Parameter { outer: Quote::None });
                return Step::After(index + 2);
            }
            Some('\'') => {
                state.quote = Quote::Ansi;
                return Step::After(index + 2);
            }
            Some('[') => {
                state.frames.push(Frame::Bracket { depth: 1 });
                return Step::After(index + 2);
            }
            _ => {}
        },
        '}' => {
            if state.close_parameter() {
                return Step::Next;
            }
        }
        _ => {}
    }
    Step::Next
}

/// Opens a backquote command substitution, or closes the top one when
/// the scan is in it.
pub fn read_backtick(state: &mut Scan) -> Step {
    if state.quote == Quote::None && state.close_backtick() {
        return Step::Next;
    }
    state.frames.push(Frame::Backtick { outer: state.quote });
    state.quote = Quote::None;
    state.word_start = true;
    state.command_start = true;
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
    if closing == '"' && letter == '`' {
        return read_backtick(state);
    }
    if closing == '"' && letter == '$' {
        match letters.get(index + 1).copied() {
            Some('(') => return start_dollar(state, letters, index),
            Some('{') => {
                state.frames.push(Frame::Parameter { outer: state.quote });
                state.quote = Quote::None;
                state.word_start = false;
                state.command_start = false;
                return Step::After(index + 2);
            }
            Some('[') => {
                state.frames.push(Frame::Bracket { depth: 1 });
                state.word_start = false;
                state.command_start = false;
                return Step::After(index + 2);
            }
            _ => {}
        }
    }
    Step::Next
}

/// Starts a command substitution or arithmetic expansion at `$(`, when
/// the characters at the index are one.
pub fn start_dollar(state: &mut Scan, letters: &[char], index: usize) -> Step {
    let outer = state.quote;
    if letters.get(index + 2) == Some(&'(') {
        state.frames.push(Frame::Arithmetic { depth: 2 });
        state.word_start = false;
        state.command_start = false;
        return Step::After(index + 3);
    }
    let case_base = state.cases.len();
    state.frames.push(Frame::Command {
        depth: 1,
        outer,
        case_base,
    });
    state.quote = Quote::None;
    state.word_start = true;
    state.command_start = true;
    Step::After(index + 2)
}

/// Opens a quote on the character, when it is a quote.
pub const fn read_quote(state: &mut Scan, letter: char) {
    match letter {
        '\'' => state.quote = Quote::Single,
        '"' => state.quote = Quote::Double,
        _ => {}
    }
}

/// Returns whether the character ends a word outside quotes.
pub const fn is_word_break(letter: char) -> bool {
    letter.is_whitespace() || matches!(letter, '|' | '&' | ';' | '(' | ')' | '<' | '>')
}

/// Returns whether the word starts at the index and ends there, with no
/// quote or escape of its own.
pub fn is_word(letters: &[char], index: usize, word: &str) -> bool {
    let mut at = index;
    for letter in word.chars() {
        if letters.get(at).copied() != Some(letter) {
            return false;
        }
        at += 1;
    }
    letters.get(at).is_none_or(|letter| is_word_break(*letter))
}
