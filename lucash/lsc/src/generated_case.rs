//! The `case` commands inside a command substitution on a line.

use crate::{
    generated_quote::{Case, CaseFrame, Frame, Step},
    generated_scan::is_word,
    generated_state::Scan,
};

/// Reads a `case`, `in`, or `esac` keyword of a `case` command inside a
/// command substitution, when it starts at a word start at the index.
pub fn read_case_word(state: &mut Scan, letters: &[char], index: usize) -> Option<Step> {
    if is_word(letters, index, "case") && opens_case(state) {
        open_case(state);
        return Some(Step::After(index + 4));
    }
    if is_word(letters, index, "in") && start_case_patterns(state) {
        return Some(Step::After(index + 2));
    }
    if is_word(letters, index, "esac") && end_case(state) {
        return Some(Step::After(index + 4));
    }
    None
}

/// Returns whether a `case` at a word start opens a `case` command in
/// the top command substitution: it must be in command position, and
/// outside the patterns of another `case` command.
fn opens_case(state: &Scan) -> bool {
    state.command_start
        && matches!(state.frames.last(), Some(Frame::Command { .. }))
        && current_case(state).is_none_or(|case| case.state == Case::Body)
}

/// Starts a `case` command inside the top command substitution of the
/// scan.
fn open_case(state: &mut Scan) {
    state.cases.push(CaseFrame {
        state: Case::Word,
        depth: 0,
        pattern_start: false,
    });
    state.word_start = false;
    state.command_start = false;
}

/// Moves the top `case` command of a command substitution to its
/// patterns after `in`, and returns whether it was read before `in`.
fn start_case_patterns(state: &mut Scan) -> bool {
    let Some(Frame::Command { depth, .. }) = state.frames.last().copied() else {
        return false;
    };
    let Some(case) = current_case_mut(state) else {
        return false;
    };
    if case.state != Case::Word {
        return false;
    }
    case.state = Case::Pattern;
    case.depth = depth;
    case.pattern_start = true;
    state.word_start = false;
    state.command_start = false;
    true
}

/// Ends the top `case` command of a command substitution after `esac`
/// in its patterns, and returns whether there was one.
fn end_case(state: &mut Scan) -> bool {
    let Some(case) = current_case(state) else {
        return false;
    };
    if case.state != Case::Pattern || !case.pattern_start {
        return false;
    }
    if state.cases.pop().is_none() {
        return false;
    }
    state.word_start = false;
    state.command_start = false;
    true
}

/// Returns the top `case` command of the command substitution, if one is
/// in it.
fn current_case(state: &Scan) -> Option<CaseFrame> {
    let Some(Frame::Command { case_base, .. }) = state.frames.last().copied() else {
        return None;
    };
    if state.cases.len() <= case_base {
        return None;
    }
    state.cases.last().copied()
}

/// Returns the top `case` command of the command substitution for a
/// change, if one is in it.
fn current_case_mut(state: &mut Scan) -> Option<&mut CaseFrame> {
    let Some(Frame::Command { case_base, .. }) = state.frames.last().copied() else {
        return None;
    };
    if state.cases.len() <= case_base {
        return None;
    }
    state.cases.last_mut()
}

/// Returns whether a `case` command of the command substitution waits
/// for the end of a pattern.
fn in_case_pattern(state: &Scan) -> bool {
    current_case(state).is_some_and(|case| case.state == Case::Pattern)
}

/// Notes that a pattern word or a `|` has started a pattern, so an
/// `esac` in it is a pattern word and not the end of the `case`.
pub fn start_pattern_word(state: &mut Scan) {
    if let Some(case) = current_case_mut(state)
        && case.state == Case::Pattern
    {
        case.pattern_start = false;
    }
}

/// Reads the `(` of a pattern that starts with one, or counts an open
/// parenthesis of the command substitution.
pub fn read_open_paren(state: &mut Scan) -> Option<Step> {
    if state.word_start && in_case_pattern(state) {
        start_pattern_word(state);
        state.word_start = false;
        state.command_start = false;
        return Some(Step::Next);
    }
    state.increment_command();
    None
}

/// Reads a `)` as the end of a case pattern or of a command
/// substitution.
pub fn read_close_paren(state: &mut Scan, index: usize) -> Option<Step> {
    if read_case_close(state) || state.close_command() {
        return Some(Step::After(index + 1));
    }
    None
}

/// Moves a `case` command of the command substitution from a pattern to
/// its body at the `)`, and returns whether the `)` ended a pattern.
fn read_case_close(state: &mut Scan) -> bool {
    let Some(Frame::Command { depth, .. }) = state.frames.last().copied() else {
        return false;
    };
    let Some(case) = current_case_mut(state) else {
        return false;
    };
    if case.state != Case::Pattern || case.depth != depth {
        return false;
    }
    case.state = Case::Body;
    state.word_start = true;
    state.command_start = true;
    true
}

/// Reads a `;;`, `;&`, or `;;&` that ends a branch of a `case` command
/// inside a command substitution.
pub fn read_plain_case_end(state: &mut Scan, letters: &[char], index: usize) -> Option<Step> {
    if letters.get(index) != Some(&';') {
        return None;
    }
    let next = read_branch_end(state, letters, index)?;
    Some(Step::After(next))
}

/// Moves the top `case` command of the command substitution from a body
/// to its patterns, and returns the index after its `;;`, `;&`, or `;;&`.
fn read_branch_end(state: &mut Scan, letters: &[char], index: usize) -> Option<usize> {
    let next = match letters.get(index + 1).copied() {
        Some(';') if letters.get(index + 2) == Some(&'&') => index + 3,
        Some(';' | '&') => index + 2,
        _ => return None,
    };
    let case = current_case_mut(state)?;
    if case.state != Case::Body {
        return None;
    }
    case.state = Case::Pattern;
    case.pattern_start = true;
    state.word_start = true;
    state.command_start = false;
    Some(next)
}
