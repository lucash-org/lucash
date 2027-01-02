//! The function scope of the names that hold only numbers.
//!
//! In bash, a `local` name of a function hides each other variable of that
//! name while the function runs. Thus a read in a function has the type of
//! the declarations of the function when a command of the function body
//! that always runs declares the name before the read. Each other read
//! keeps the rule of the file: each declaration of the name in the file
//! gives a number. Bash scope is dynamic, so a name that a function does
//! not declare can come from the function that calls it.
//!
//! The places are byte offsets of the translated program, so the order of
//! two commands on one line counts too.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::RangeInclusive,
};

use brush_parser::ast::{
    BraceGroupCommand, Command, CompoundCommand, CompoundListItem, SeparatorOperator, SimpleCommand,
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
    body: RangeInclusive<usize>,
    names: BTreeMap<&'program str, Local>,
}

/// The declarations of one name in one function.
struct Local {
    /// The end of the first declaration that always runs.
    always_after: Option<usize>,
    /// `true` if each declaration of the name in the function gives a number.
    is_number: bool,
}

impl<'program> Scopes<'program> {
    /// Collects the names that hold only numbers in a program.
    pub fn new(found: &Found<'program>, functions: &[TypedFunction], aliases: &Aliases) -> Self {
        let declarations = numbers::declarations(found, functions, aliases);
        let bodies: Vec<&BraceGroupCommand> = found
            .functions
            .iter()
            .filter_map(|definition| {
                let CompoundCommand::BraceGroup(group) = &definition.body.0 else {
                    return None;
                };
                Some(group)
            })
            .collect();
        Self {
            file: numbers::only_numbers(&declarations),
            functions: bodies
                .iter()
                .map(|group| Scope::new(group, &bodies, &declarations))
                .collect(),
        }
    }

    /// Returns the scope at one place for the text of a command
    /// substitution there: lsc parses that text by itself, so its places
    /// are not places of the program.
    pub fn at(&self, offset: Option<usize>) -> Self {
        Self {
            file: self.numbers_at(offset),
            functions: Vec::new(),
        }
    }

    /// Returns the scope without the names that the text of a command
    /// substitution declares: a function or a subshell there can hide them
    /// with a value of any type.
    pub fn without(&self, declared: &BTreeSet<&str>) -> Self {
        Self {
            file: self
                .file
                .iter()
                .filter(|name| !declared.contains(*name))
                .copied()
                .collect(),
            functions: Vec::new(),
        }
    }

    /// Returns the names that hold only numbers at a byte offset. The
    /// innermost function at the offset decides for each name that it
    /// always declares before the offset.
    pub fn numbers_at(&self, offset: Option<usize>) -> BTreeSet<&'program str> {
        let mut numbers = self.file.clone();
        let Some(offset) = offset else {
            return numbers;
        };
        let innermost = self
            .functions
            .iter()
            .filter(|scope| scope.body.contains(&offset))
            .min_by_key(|scope| scope.body.end() - scope.body.start());
        let Some(scope) = innermost else {
            return numbers;
        };
        let decided = scope
            .names
            .iter()
            .filter(|(_name, local)| local.always_after.is_some_and(|end| end <= offset));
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
    /// Collects the declarations of a function body. A declaration in a
    /// function that the body defines belongs to that function.
    fn new(
        group: &BraceGroupCommand,
        bodies: &[&BraceGroupCommand],
        declarations: &[Declaration<'program>],
    ) -> Self {
        let body = bytes_of(group);
        let nested: Vec<RangeInclusive<usize>> = bodies
            .iter()
            .map(|other| bytes_of(other))
            .filter(|other| other != &body && body.contains(other.start()))
            .collect();
        let inside: Vec<&Declaration<'program>> = declarations
            .iter()
            .filter(|declaration| {
                declaration.bytes.is_some_and(|(start, _end)| {
                    body.contains(&start) && !nested.iter().any(|other| other.contains(&start))
                })
            })
            .collect();
        let mut names: BTreeMap<&str, Local> = BTreeMap::new();
        for declaration in inside.iter().filter(|found| found.gives_type) {
            let local = names.entry(declaration.name).or_insert(Local {
                always_after: None,
                is_number: true,
            });
            local.is_number = local.is_number && declaration.is_number;
        }
        for (name, end) in always_after(&inside, &always_run(group)) {
            if let Some(local) = names.get_mut(name) {
                local.always_after = Some(end);
            }
        }
        Self { body, names }
    }
}

fn bytes_of(group: &BraceGroupCommand) -> RangeInclusive<usize> {
    group.loc.start.byte_offset..=group.loc.end.byte_offset
}

/// Returns, for each name, the end of the first declaration that always
/// runs. A typed declaration of two commands, such as
/// `local count=5 | cat; __lucash_type local count …`, always runs only if
/// both commands do, because only the first one makes the variable.
fn always_after<'program>(
    inside: &[&Declaration<'program>],
    always: &[&SimpleCommand],
) -> BTreeMap<&'program str, usize> {
    let runs = |command: &SimpleCommand| always.iter().any(|item| std::ptr::eq(*item, command));
    let mut after: BTreeMap<&str, usize> = BTreeMap::new();
    for declaration in inside.iter().filter(|found| found.gives_type) {
        let both_run =
            declaration.command.is_some_and(runs) && declaration.bash_half.is_none_or(runs);
        let Some((_start, end)) = declaration.bytes.filter(|_bytes| both_run) else {
            continue;
        };
        after
            .entry(declaration.name)
            .and_modify(|first| *first = (*first).min(end))
            .or_insert(end);
    }
    after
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
