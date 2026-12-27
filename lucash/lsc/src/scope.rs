//! The function scope of the names that hold only numbers.
//!
//! In bash, a `local` name of a function hides each other variable of that
//! name while the function runs. Thus a read in a function has the type of
//! the declarations of the function when a command of the function body
//! that always runs declares the name on the line of the read or before it.
//! Each other read keeps the rule of the file: each declaration of the name
//! in the file gives a number. Bash scope is dynamic, so a name that a
//! function does not declare can come from the function that calls it.

use std::collections::{BTreeMap, BTreeSet};

use brush_parser::ast::{
    BraceGroupCommand, Command, CompoundCommand, CompoundListItem, FunctionDefinition,
    SeparatorOperator, SimpleCommand,
};
use lucash_syntax::TypedFunction;

use crate::{
    aliases::Aliases,
    calls::Found,
    numbers::{self, Declaration},
};

/// The names that hold only numbers, in the file and in each function.
pub struct Scopes<'program> {
    file: BTreeSet<&'program str>,
    functions: Vec<Scope<'program>>,
}

/// The names that one function declares.
struct Scope<'program> {
    first_line: usize,
    last_line: usize,
    names: BTreeMap<&'program str, Local>,
}

/// The declarations of one name in one function.
struct Local {
    /// The first line where a command that always runs declares the name.
    always_from: Option<usize>,
    /// `true` if each declaration of the name in the function gives a number.
    is_number: bool,
}

impl<'program> Scopes<'program> {
    /// Collects the names that hold only numbers in a program.
    pub fn new(found: &Found<'program>, functions: &[TypedFunction], aliases: &Aliases) -> Self {
        let declarations = numbers::declarations(found, functions, aliases);
        Self {
            file: numbers::only_numbers(&declarations),
            functions: found
                .functions
                .iter()
                .filter_map(|definition| Scope::new(definition, &declarations))
                .collect(),
        }
    }

    /// Returns the names that hold only numbers at a line. The innermost
    /// function at the line decides for each name that it always declares
    /// before the line.
    pub fn numbers_at(&self, line: Option<usize>) -> BTreeSet<&'program str> {
        let mut numbers = self.file.clone();
        let Some(line) = line else {
            return numbers;
        };
        let innermost = self
            .functions
            .iter()
            .filter(|scope| (scope.first_line..=scope.last_line).contains(&line))
            .min_by_key(|scope| scope.last_line - scope.first_line);
        let Some(scope) = innermost else {
            return numbers;
        };
        let decided = scope
            .names
            .iter()
            .filter(|(_name, local)| local.always_from.is_some_and(|first| first <= line));
        for (name, local) in decided {
            if local.is_number {
                numbers.insert(name);
            } else {
                numbers.remove(name);
            }
        }
        numbers
    }
}

impl<'program> Scope<'program> {
    fn new(
        definition: &'program FunctionDefinition,
        declarations: &[Declaration<'program>],
    ) -> Option<Self> {
        let CompoundCommand::BraceGroup(group) = &definition.body.0 else {
            return None;
        };
        let (first_line, last_line) = (group.loc.start.line, group.loc.end.line);
        let inside: Vec<(&Declaration<'program>, usize)> = declarations
            .iter()
            .filter_map(|declaration| {
                let line = declaration.line?;
                (first_line..=last_line)
                    .contains(&line)
                    .then_some((declaration, line))
            })
            .collect();
        let mut names: BTreeMap<&str, Local> = BTreeMap::new();
        for (declaration, _line) in inside.iter().filter(|(found, _line)| found.gives_type) {
            let local = names.entry(declaration.name).or_insert(Local {
                always_from: None,
                is_number: true,
            });
            local.is_number = local.is_number && declaration.is_number;
        }
        for ((name, line), runs) in lines_that_run(&inside, &always_run(group)) {
            if let Some(local) = names.get_mut(name).filter(|_local| runs) {
                local.always_from = Some(local.always_from.map_or(line, |first| first.min(line)));
            }
        }
        Some(Self {
            first_line,
            last_line,
            names,
        })
    }
}

/// Returns, for each name and line, `true` if each command on the line
/// that declares the name always runs. A typed declaration can be two
/// commands, such as `local count=5 | cat; __lucash_type local count …`,
/// and only the first one makes the variable.
fn lines_that_run<'program>(
    inside: &[(&Declaration<'program>, usize)],
    always: &[&SimpleCommand],
) -> BTreeMap<(&'program str, usize), bool> {
    let mut lines: BTreeMap<(&str, usize), bool> = BTreeMap::new();
    for (declaration, line) in inside {
        let runs = declaration
            .command
            .is_some_and(|command| always.iter().any(|item| std::ptr::eq(*item, command)));
        let entry = lines.entry((declaration.name, *line)).or_insert(true);
        *entry = *entry && runs;
    }
    lines
}

/// Returns each command of a function body that always runs in the shell
/// of the function: a simple command that is the first command of an item
/// of the body, not in a pipeline and not in the background.
fn always_run(group: &BraceGroupCommand) -> Vec<&SimpleCommand> {
    group
        .list
        .0
        .iter()
        .filter_map(|CompoundListItem(and_or, separator)| {
            if matches!(separator, SeparatorOperator::Async) {
                return None;
            }
            match and_or.first.seq.as_slice() {
                [Command::Simple(command)] => Some(command),
                _ => None,
            }
        })
        .collect()
}
