//! The typed function of a function definition in the translated bash.

use brush_parser::ast::{FunctionDefinition, SimpleCommand};
use lucash_syntax::{BLOCK_PREFIX, TypedFunction, contract::BODY_PREFIX};

use crate::calls::Found;

/// Returns the typed function that a definition belongs to: the function
/// with that name, or, for the body function of a function with an
/// `ensures` clause, that function.
pub fn typed_function<'functions>(
    functions: &'functions [TypedFunction],
    definition: &str,
) -> Option<&'functions TypedFunction> {
    let name = definition.strip_prefix(BODY_PREFIX).unwrap_or(definition);
    functions.iter().find(|function| function.name == name)
}

/// Returns the typed function of a definition. The translation puts a call
/// of `__lucash_signature_define` on the line of each typed definition, so
/// the definition with the k-th such call of a name has the k-th signature
/// of that name, also when the file defines the name again. The body
/// function of an `ensures` clause comes after the line of its function, so
/// it has the signature of the last such call before it.
pub fn signature_of<'functions>(
    found: &Found<'_>,
    functions: &'functions [TypedFunction],
    definition: &FunctionDefinition,
) -> Option<&'functions TypedFunction> {
    let definition_name = definition.fname.value.as_str();
    let name = definition_name
        .strip_prefix(BODY_PREFIX)
        .unwrap_or(definition_name);
    let line = definition.fname.loc.as_ref()?.start.line;
    let calls: Vec<usize> = found
        .commands
        .iter()
        .filter(|command| defines_signature(command, name))
        .filter_map(|command| Some(command.word_or_name.as_ref()?.loc.as_ref()?.start.line))
        .collect();
    let is_body = definition_name != name;
    if !is_body && !calls.contains(&line) {
        return None;
    }
    let index = calls
        .iter()
        .filter(|call| **call <= line)
        .count()
        .checked_sub(1)?;
    functions
        .iter()
        .filter(|function| function.name == name)
        .nth(index)
}

fn defines_signature(command: &SimpleCommand, name: &str) -> bool {
    command
        .word_or_name
        .as_ref()
        .is_some_and(|word| word.value == "__lucash_signature_define")
        && crate::arguments(command)
            .next()
            .is_some_and(|word| word.value == name)
}

/// Returns `true` if the translator made the function for a block on a
/// call: the body of the block, or its thunk.
pub fn is_block(definition: &str) -> bool {
    definition.starts_with(BLOCK_PREFIX)
}
