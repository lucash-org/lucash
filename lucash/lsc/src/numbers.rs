//! The names that hold only numbers.

use std::collections::{BTreeMap, BTreeSet};

use brush_parser::ast::{
    Command, CommandPrefixOrSuffixItem, CompoundCommand, CompoundListItem, SimpleCommand,
    SourceLocation,
};
use lucash_syntax::{TypedFunction, types::Type};

use crate::{
    aliases::Aliases,
    calls::Found,
    strict::{DECLARATION_COMMANDS, assigned_name},
    words,
};

/// A declaration of a name: a declaration command, a typed parameter, or
/// the name of a `for` loop.
pub struct Declaration<'program> {
    /// The name.
    pub name: &'program str,
    /// `true` if the declaration gives the type `number` or `integer`.
    pub is_number: bool,
    /// The byte offsets of the start and the end of the declaration.
    pub bytes: Option<(usize, usize)>,
    /// The command of the declaration. A loop has no command.
    pub command: Option<&'program SimpleCommand>,
    /// The bash half of a typed declaration of two commands, which makes
    /// the variable (see [`crate::pairs`]).
    pub bash_half: Option<&'program SimpleCommand>,
    /// `false` for the bash command of a typed declaration, such as
    /// `local count` before `__lucash_type`: the call of `__lucash_type` on
    /// its line gives the type.
    pub gives_type: bool,
}

/// Returns each name that the declarations give only the type `number`. A
/// name with one other declaration is not a number.
pub fn only_numbers<'program>(declarations: &[Declaration<'program>]) -> BTreeSet<&'program str> {
    let mut only_numbers: BTreeMap<&str, bool> = BTreeMap::new();
    for declaration in declarations
        .iter()
        .filter(|declaration| declaration.gives_type)
    {
        let entry = only_numbers.entry(declaration.name).or_insert(true);
        *entry = *entry && declaration.is_number;
    }
    only_numbers
        .into_iter()
        .filter_map(|(name, is_number)| is_number.then_some(name))
        .collect()
}

/// Returns each name that a typed function binds to a `block` parameter.
pub fn block_names<'program>(
    found: &Found<'program>,
    functions: &[TypedFunction],
) -> BTreeSet<&'program str> {
    parameter_bindings(found, functions)
        .into_iter()
        .flat_map(|(binding, types)| {
            declared_names(suffix_items(binding))
                .into_iter()
                .zip(types.iter())
        })
        .filter(|(_name, type_name)| *type_name == lucash_syntax::BLOCK_TYPE)
        .map(|(name, _type_name)| name)
        .collect()
}

/// Returns each declaration of a program.
pub fn declarations<'program>(
    found: &Found<'program>,
    functions: &[TypedFunction],
    aliases: &Aliases,
) -> Vec<Declaration<'program>> {
    let bindings = parameter_bindings(found, functions);
    let pairs = crate::pairs::pairs(found);
    let pairs = &pairs;
    let commands = found.commands.iter().flat_map(move |command| {
        let parameter_types = bindings
            .iter()
            .find(|(binding, _types)| std::ptr::eq(*binding, *command))
            .map(|(_binding, types)| *types);
        let bytes = command
            .location()
            .map(|span| (span.start.byte_offset, span.end.byte_offset));
        command_declarations(command, parameter_types, aliases)
            .into_iter()
            .map(move |(name, is_number)| Declaration {
                name,
                is_number,
                bytes,
                command: Some(*command),
                bash_half: crate::pairs::bash_half(pairs, command),
                gives_type: !crate::pairs::is_bash_half(pairs, command, name),
            })
    });
    let loops = found.loops.iter().map(|clause| Declaration {
        name: clause.variable_name.as_str(),
        is_number: false,
        bytes: Some((clause.loc.start.byte_offset, clause.loc.end.byte_offset)),
        command: None,
        bash_half: None,
        gives_type: true,
    });
    commands.chain(loops).collect()
}

/// Returns the `local` command that binds the parameters of each typed
/// function, with the types of the parameters. A function without
/// parameters has no such command, so its first command is code of the
/// file.
pub fn parameter_bindings<'program, 'functions>(
    found: &Found<'program>,
    functions: &'functions [TypedFunction],
) -> Vec<(&'program SimpleCommand, &'functions [String])> {
    found
        .functions
        .iter()
        .filter_map(|definition| {
            let function = crate::generated::typed_function(functions, &definition.fname.value)
                .filter(|function| !function.parameter_types.is_empty())?;
            let binding = first_command(&definition.body.0)?;
            Some((binding, function.parameter_types.as_slice()))
        })
        .collect()
}

fn first_command(body: &CompoundCommand) -> Option<&SimpleCommand> {
    let CompoundCommand::BraceGroup(group) = body else {
        return None;
    };
    let CompoundListItem(and_or, _separator) = group.list.0.first()?;
    match and_or.first.seq.first()? {
        Command::Simple(command) => Some(command),
        Command::Compound(..) | Command::Function(_) => None,
    }
}

fn command_declarations<'program>(
    command: &'program SimpleCommand,
    parameter_types: Option<&[String]>,
    aliases: &Aliases,
) -> Vec<(&'program str, bool)> {
    if let Some(types) = parameter_types {
        let are_numbers = types.iter().map(|type_name| is_numeric(type_name, aliases));
        return declared_names(suffix_items(command))
            .into_iter()
            .zip(are_numbers)
            .collect();
    }
    let Some(command_name) = &command.word_or_name else {
        return Vec::new();
    };
    if command_name.value == "__lucash_declare" || command_name.value == "__lucash_type" {
        return lucash_declaration(command, aliases).into_iter().collect();
    }
    let Some((name, items)) = words::invocation_items(command) else {
        return Vec::new();
    };
    if DECLARATION_COMMANDS.contains(&words::literal(name).as_str()) {
        return declared_names(items)
            .into_iter()
            .map(|declared| (declared, false))
            .collect();
    }
    Vec::new()
}

/// Returns the names of the items of a declaration command.
pub fn declared_names<'program>(
    items: impl IntoIterator<Item = &'program CommandPrefixOrSuffixItem>,
) -> Vec<&'program str> {
    items
        .into_iter()
        .filter_map(|item| match item {
            CommandPrefixOrSuffixItem::AssignmentWord(assignment, _word) => {
                Some(assigned_name(assignment))
            }
            CommandPrefixOrSuffixItem::Word(word) if !word.value.starts_with('-') => {
                word.value.split('=').next()
            }
            CommandPrefixOrSuffixItem::Word(_)
            | CommandPrefixOrSuffixItem::IoRedirect(_)
            | CommandPrefixOrSuffixItem::ProcessSubstitution(..) => None,
        })
        .collect()
}

/// Returns the name of a `const` or `var` declaration, and whether its type
/// is `number`. The words are: keyword, name, type, expression.
fn lucash_declaration<'program>(
    command: &'program SimpleCommand,
    aliases: &Aliases,
) -> Option<(&'program str, bool)> {
    let mut words = suffix_items(command).filter_map(|item| match item {
        CommandPrefixOrSuffixItem::Word(word) => Some(word),
        CommandPrefixOrSuffixItem::AssignmentWord(..)
        | CommandPrefixOrSuffixItem::IoRedirect(_)
        | CommandPrefixOrSuffixItem::ProcessSubstitution(..) => None,
    });
    let _keyword = words.next()?;
    let name = words.next()?;
    let type_text = brush_parser::unquote_str(&words.next()?.value);
    Some((name.value.as_str(), is_numeric(&type_text, aliases)))
}

fn is_numeric(type_name: &str, aliases: &Aliases) -> bool {
    matches!(
        aliases.type_of(type_name),
        Some(Type::Number | Type::Integer)
    )
}

fn suffix_items(command: &SimpleCommand) -> impl Iterator<Item = &CommandPrefixOrSuffixItem> {
    command.suffix.iter().flat_map(|suffix| suffix.0.iter())
}
