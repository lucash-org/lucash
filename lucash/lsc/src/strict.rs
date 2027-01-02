//! The strict rules: each function and each new name needs a type.

use std::{borrow::Cow, collections::BTreeSet};

use brush_parser::{
    SourceSpan,
    ast::{Assignment, AssignmentName, CommandPrefixOrSuffixItem, SimpleCommand, Word},
};
use lucash_syntax::TypedFunction;

use crate::{Diagnostic, calls::Found, shell_variables::SHELL_VARIABLES, words};

/// The commands that declare names. Their assignment words do not split.
pub const DECLARATION_COMMANDS: [&str; 7] = [
    "__lucash_declare",
    "__lucash_local",
    "local",
    "declare",
    "typeset",
    "readonly",
    "export",
];

/// Returns the errors of the strict rules in a program.
/// `imported` holds the names that the imports of the script give it, or
/// `None` if lsc cannot see them, and `inherited` holds the names that
/// the caller passes in the environment.
pub fn check(
    script: &crate::Script<'_>,
    found: &Found<'_>,
    functions: &[TypedFunction],
    (imported, inherited): (Option<&crate::unset_names::Imported>, &BTreeSet<String>),
) -> Vec<Diagnostic> {
    let file = script.name;
    let mut diagnostics = untyped_functions(file, found, functions);
    let names = imported.map(|imported| &imported.names);
    diagnostics.extend(new_names(file, found, names));
    diagnostics.extend(untyped_declarations(file, found, functions));
    diagnostics.extend(crate::strict_positionals::positional_errors(
        file, found, functions,
    ));
    diagnostics.extend(crate::strict_reads::environment_errors(
        script, found, inherited,
    ));
    diagnostics
}

/// The declaration commands that need a type in a strict file. `readonly`
/// gives a constant, and `export` gives an environment variable.
const TYPED_COMMANDS: [&str; 3] = ["local", "declare", "typeset"];

/// The flags that give a declared name a type, or that make a name without
/// a value of its own: `-i` a number, `-a` and `-A` arrays, `-r` a
/// constant, `-n` an indirect name, and `-x` an environment variable.
const TYPE_FLAGS: [char; 6] = ['i', 'a', 'A', 'r', 'n', 'x'];

/// Returns an error for each name of `local`, `declare`, or `typeset`
/// without a type. A shell variable has a type already, and the `local`
/// that binds the parameters of a typed function has their types.
fn untyped_declarations(
    file: &str,
    found: &Found<'_>,
    functions: &[TypedFunction],
) -> Vec<Diagnostic> {
    let pairs = crate::pairs::pairs(found);
    let bindings = crate::numbers::parameter_bindings(found, functions);
    found
        .commands
        .iter()
        .filter(|command| {
            !bindings
                .iter()
                .any(|(binding, _types)| std::ptr::eq(*binding, **command))
        })
        .filter_map(|command| {
            let (name, items) = words::invocation_items(command)?;
            let keyword = words::literal(name);
            let needs_type = TYPED_COMMANDS.contains(&keyword.as_str());
            (needs_type && !has_type_flag(&items)).then_some((keyword, *command, items))
        })
        .flat_map(|(keyword, command, items)| {
            let pairs = &pairs;
            declared_words(&items)
                .into_iter()
                .filter(move |(name, _span)| {
                    !SHELL_VARIABLES.contains(&name.as_ref())
                        && !crate::pairs::is_bash_half(pairs, command, name)
                })
                .map(move |(name, span)| {
                    let message = format!(
                        "`{name}` has no declared type; add one, as in `{keyword} {name}: string`"
                    );
                    at(file, span, message)
                })
        })
        .collect()
}

fn has_type_flag(items: &[&CommandPrefixOrSuffixItem]) -> bool {
    items.iter().any(|item| {
        matches!(item, CommandPrefixOrSuffixItem::Word(word)
            if is_flag(word) && words::literal(word).contains(TYPE_FLAGS))
    })
}

fn is_flag(word: &Word) -> bool {
    words::literal(word).starts_with('-')
}

/// Returns each name that a declaration command declares, with its place.
/// The name of a word is the text before `=` after bash removes the
/// quotes, as in `local "PATH=/usr/bin"`.
fn declared_words<'program>(
    items: &[&'program CommandPrefixOrSuffixItem],
) -> Vec<(Cow<'program, str>, &'program SourceSpan)> {
    items
        .iter()
        .filter_map(|item| match item {
            CommandPrefixOrSuffixItem::AssignmentWord(assignment, _word) => {
                Some((Cow::Borrowed(assigned_name(assignment)), &assignment.loc))
            }
            CommandPrefixOrSuffixItem::Word(word) if !is_flag(word) => {
                let text = words::literal(word);
                let name = text.split('=').next()?;
                let name = name.strip_suffix('+').unwrap_or(name).to_owned();
                Some((Cow::Owned(name), word.loc.as_ref()?))
            }
            CommandPrefixOrSuffixItem::Word(_)
            | CommandPrefixOrSuffixItem::IoRedirect(_)
            | CommandPrefixOrSuffixItem::ProcessSubstitution(..) => None,
        })
        .collect()
}

fn untyped_functions(
    file: &str,
    found: &Found<'_>,
    functions: &[TypedFunction],
) -> Vec<Diagnostic> {
    found
        .functions
        .iter()
        .map(|definition| &definition.fname)
        .filter(|name| !crate::generated::is_block(&name.value))
        .filter(|name| crate::generated::typed_function(functions, &name.value).is_none())
        .filter_map(|name| {
            let message = format!("function `{}` has no typed signature", name.value);
            Some(at(file, name.loc.as_ref()?, message))
        })
        .collect()
}

/// Returns an error for each assignment to a new name. A name that the
/// file declares, a shell variable, and a name that an imported module sets
/// are not new. If lsc cannot see the names of a module (`imported` is
/// `None`), each name that the file does not declare is new, as for a file
/// without imports.
fn new_names(
    file: &str,
    found: &Found<'_>,
    imported: Option<&BTreeSet<String>>,
) -> Vec<Diagnostic> {
    let mut known = declared_names(found);
    known.extend(SHELL_VARIABLES);
    known.extend(imported.into_iter().flatten().map(String::as_str));
    let statements = found
        .commands
        .iter()
        .filter(|command| command.word_or_name.is_none());
    let mut diagnostics = Vec::new();
    for assignment in statements.flat_map(|command| assignments(command)) {
        let name = assigned_name(assignment);
        if known.insert(name) {
            let message = format!("`{name}` has no declared type; declare it with var or const");
            diagnostics.push(at(file, &assignment.loc, message));
        }
    }
    diagnostics
}

/// Returns each name that a declaration command or a call of
/// `__lucash_type` declares. The command can be after `builtin` or
/// `command`, and in quotes.
pub fn declared_names<'program>(found: &Found<'program>) -> BTreeSet<&'program str> {
    let declarations = found.commands.iter().filter_map(|command| {
        let (name, items) = words::invocation_items(command)?;
        DECLARATION_COMMANDS
            .contains(&words::literal(name).as_str())
            .then_some(items)
    });
    let typed = found
        .commands
        .iter()
        .filter(|command| crate::strict_positionals::is_type_call(command))
        .filter_map(|command| crate::arguments(command).nth(1))
        .map(|word| word.value.as_str());
    declarations
        .flatten()
        .filter_map(|item| match item {
            CommandPrefixOrSuffixItem::AssignmentWord(assignment, _word) => {
                Some(assigned_name(assignment))
            }
            CommandPrefixOrSuffixItem::Word(word) => words::declared_name(word),
            CommandPrefixOrSuffixItem::IoRedirect(_)
            | CommandPrefixOrSuffixItem::ProcessSubstitution(..) => None,
        })
        .chain(typed)
        .collect()
}

pub fn assignments(command: &SimpleCommand) -> impl Iterator<Item = &Assignment> {
    command.prefix.iter().flat_map(|prefix| {
        prefix.0.iter().filter_map(|item| match item {
            CommandPrefixOrSuffixItem::AssignmentWord(assignment, _word) => Some(assignment),
            CommandPrefixOrSuffixItem::Word(_)
            | CommandPrefixOrSuffixItem::IoRedirect(_)
            | CommandPrefixOrSuffixItem::ProcessSubstitution(..) => None,
        })
    })
}

/// Returns the name that an assignment sets.
pub fn assigned_name(assignment: &Assignment) -> &str {
    let name = raw_assigned_name(assignment);
    name.strip_prefix(lucash_syntax::VALUE_PREFIX)
        .unwrap_or(name)
}

pub const fn raw_assigned_name(assignment: &Assignment) -> &str {
    match &assignment.name {
        AssignmentName::VariableName(name) | AssignmentName::ArrayElementName(name, _) => {
            name.as_str()
        }
    }
}

fn at(file: &str, span: &SourceSpan, message: String) -> Diagnostic {
    Diagnostic::at(file, span.start.line, span.start.column, message)
}
