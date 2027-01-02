//! The bash half of a typed declaration.
//!
//! A typed declaration with a value of one word is one command: the value
//! is a prefix assignment of `__lucash_type`. Each other typed declaration
//! is two commands on its line: the bash declaration, then the call that
//! attaches the type, as in `local count=$(…); __lucash_type local count …`.
//! Only the bash half makes the variable.

use brush_parser::ast::{SimpleCommand, SourceLocation};

use crate::{calls::Found, numbers, words};

/// A call of `__lucash_type` and the bash declaration before it.
pub struct Pair<'program> {
    /// The typed name.
    pub name: &'program str,
    /// The bash declaration, which makes the variable.
    pub bash: &'program SimpleCommand,
    /// The call that attaches the type.
    pub typed: &'program SimpleCommand,
}

/// Returns each call of `__lucash_type` without a prefix assignment, with
/// the last bash declaration of its name that ends before it on its line.
pub fn pairs<'program>(found: &Found<'program>) -> Vec<Pair<'program>> {
    found
        .commands
        .iter()
        .filter_map(|typed| {
            let (name, line, start) = type_call(typed)?;
            let bash = found
                .commands
                .iter()
                .filter_map(|command| {
                    let span = command.location()?;
                    let before = span.start.line == line && span.end.byte_offset <= start;
                    (before && declares(command, name)).then_some((span.end.byte_offset, *command))
                })
                .max_by_key(|(end, _command)| *end)?
                .1;
            Some(Pair { name, bash, typed })
        })
        .collect()
}

/// Returns `true` if a pair has this bash declaration of this name.
pub fn is_bash_half(pairs: &[Pair<'_>], command: &SimpleCommand, name: &str) -> bool {
    pairs
        .iter()
        .any(|pair| std::ptr::eq(pair.bash, command) && pair.name == name)
}

/// Returns the bash half of a call of `__lucash_type`, if it has one.
pub fn bash_half<'program>(
    pairs: &[Pair<'program>],
    command: &SimpleCommand,
) -> Option<&'program SimpleCommand> {
    pairs
        .iter()
        .find(|pair| std::ptr::eq(pair.typed, command))
        .map(|pair| pair.bash)
}

/// Returns the name, the line, and the start of a call of `__lucash_type`
/// without a prefix assignment.
fn type_call(command: &SimpleCommand) -> Option<(&str, usize, usize)> {
    let command_name = command.word_or_name.as_ref()?;
    if command_name.value != "__lucash_type" || command.prefix.is_some() {
        return None;
    }
    let name = crate::arguments(command).nth(1)?;
    let start = command.location()?.start;
    Some((name.value.as_str(), start.line, start.byte_offset))
}

fn declares(command: &SimpleCommand, name: &str) -> bool {
    let Some((keyword, items)) = words::invocation_items(command) else {
        return false;
    };
    crate::strict::DECLARATION_COMMANDS.contains(&words::literal(keyword).as_str())
        && numbers::declared_names(items).contains(&name)
}
