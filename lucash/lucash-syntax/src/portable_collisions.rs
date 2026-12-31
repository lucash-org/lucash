//! Collision and export helpers for portable Bash static checks.

use std::collections::{BTreeMap, BTreeSet};

use brush_parser::ast::{AssignmentName, CommandPrefixOrSuffixItem, SimpleCommand};

use crate::portable::Error;

/// Facts gathered while lowering lines for the portable target.
#[derive(Default)]
pub struct Metadata {
    /// One-based line number to the name of a lowered `const` declaration.
    pub const_lines: BTreeMap<usize, String>,
    /// Names declared as portable string arrays or rest parameters.
    pub array_names: BTreeSet<String>,
    /// Names bound as parameters of typed functions.
    pub param_names: BTreeSet<String>,
    /// Names declared as mutable typed `string` scalars.
    pub scalar_vars: BTreeSet<String>,
}

/// Validates and records a lowered `const` declaration at `line`.
pub fn record_const(
    meta: &Metadata,
    scope_consts: &mut BTreeMap<Option<String>, BTreeMap<String, usize>>,
    scope: (&Option<String>, usize),
    line: usize,
) -> Result<(), Error> {
    let Some(name) = meta.const_lines.get(&line) else {
        return Ok(());
    };
    if scope.1 > 0 {
        return Err(Error::at(
            line,
            "const inside a loop is not supported by the Bash target",
        ));
    }
    if meta.param_names.contains(name) {
        return Err(Error::at(
            line,
            "const name cannot collide with a function parameter in the Bash target",
        ));
    }
    if scope_consts
        .entry(scope.0.clone())
        .or_default()
        .insert(name.clone(), line)
        .is_some()
    {
        return Err(Error::at(
            line,
            "redeclaring const in the same scope is not supported by the Bash target",
        ));
    }
    Ok(())
}

/// Rejects exporting a declared portable array via `export`, `declare -x`, or
/// `typeset -x`.
pub fn check_export(
    meta: &Metadata,
    command: &SimpleCommand,
    target: (&str, usize),
    line: usize,
) -> Result<(), Error> {
    if !matches!(target.0, "export" | "declare" | "typeset") {
        return Ok(());
    }
    if exported_targets(command, target.0, target.1)
        .into_iter()
        .any(|name| meta.array_names.contains(&name))
    {
        return Err(Error::at(
            line,
            "exporting an array is not supported by the Bash target",
        ));
    }
    Ok(())
}

/// Rejects `const` declarations that would fail on readonly re-entry in Bash:
/// local shadowing of a top-level `const`, recursive functions containing a
/// `const`, and callees declaring a `const` with the same name as an active
/// caller's `const`.
pub fn check_const_collisions(
    scope_consts: &BTreeMap<Option<String>, BTreeMap<String, usize>>,
    calls: &BTreeMap<String, BTreeSet<String>>,
) -> Result<(), Error> {
    for (scope, consts) in scope_consts {
        let Some(function) = scope else {
            continue;
        };
        check_function_consts(function, consts, scope_consts, calls)?;
    }
    Ok(())
}

fn check_function_consts(
    function: &str,
    consts: &BTreeMap<String, usize>,
    scope_consts: &BTreeMap<Option<String>, BTreeMap<String, usize>>,
    calls: &BTreeMap<String, BTreeSet<String>>,
) -> Result<(), Error> {
    if let Some(line) = scope_consts
        .get(&None)
        .into_iter()
        .flat_map(BTreeMap::keys)
        .find_map(|name| consts.get(name))
    {
        return Err(Error::at(
            *line,
            "local const cannot shadow a top-level const in the Bash target",
        ));
    }
    let reachable = reachable_functions(function, calls);
    if reachable.contains(function)
        && let Some(&line) = consts.values().next()
    {
        return Err(Error::at(
            line,
            "const inside a recursive function is not supported by the Bash target",
        ));
    }
    check_callee_consts(consts, &reachable, scope_consts)
}

fn check_callee_consts(
    caller_consts: &BTreeMap<String, usize>,
    reachable: &BTreeSet<&str>,
    scope_consts: &BTreeMap<Option<String>, BTreeMap<String, usize>>,
) -> Result<(), Error> {
    for callee in reachable {
        let Some(inner_consts) = scope_consts.get(&Some((*callee).to_owned())) else {
            continue;
        };
        if let Some(&line) = inner_consts
            .iter()
            .find_map(|(name, line)| caller_consts.contains_key(name).then_some(line))
        {
            return Err(Error::at(
                line,
                "const cannot shadow an active caller const in the Bash target",
            ));
        }
    }
    Ok(())
}

fn reachable_functions<'calls>(
    start: &str,
    calls: &'calls BTreeMap<String, BTreeSet<String>>,
) -> BTreeSet<&'calls str> {
    let mut stack: Vec<&str> = calls
        .get(start)
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect();
    let mut seen = BTreeSet::new();
    while let Some(name) = stack.pop() {
        if seen.insert(name)
            && let Some(next) = calls.get(name)
        {
            stack.extend(next.iter().map(String::as_str));
        }
    }
    seen
}

/// Unwraps leading `command` or `builtin` prefix words (and their options)
/// to return the effective command name and the suffix index after it.
pub fn unwrap_command<'cmd>(
    command: &'cmd SimpleCommand,
    initial: &'cmd str,
) -> (&'cmd str, usize) {
    let mut name = initial;
    let mut index = 0;
    let items = command
        .suffix
        .as_ref()
        .map_or(&[][..], |suffix| suffix.0.as_slice());
    while matches!(name, "command" | "builtin") {
        let mut next_name = None;
        while let Some(item) = items.get(index) {
            index += 1;
            let CommandPrefixOrSuffixItem::Word(word) = item else {
                continue;
            };
            if word.value == "--" {
                continue;
            }
            if word.value.starts_with('-') {
                continue;
            }
            next_name = Some(word.value.as_str());
            break;
        }
        let Some(unwrapped) = next_name else {
            break;
        };
        name = unwrapped;
    }
    (name, index)
}

/// Returns the unquoted variable names exported by `export`, `declare -x`, or
/// `typeset -x`.
pub fn exported_targets(command: &SimpleCommand, command_name: &str, start: usize) -> Vec<String> {
    let mut exporting = command_name == "export";
    let mut skipped = false;
    let mut targets = Vec::new();
    let items = command
        .suffix
        .as_ref()
        .map_or(&[][..], |suffix| suffix.0.as_slice());
    for item in items.get(start..).unwrap_or_default() {
        match item {
            CommandPrefixOrSuffixItem::Word(word) => {
                let unquoted = brush_parser::unquote_str(&word.value);
                if let Some(flags) = unquoted.strip_prefix('-')
                    && !flags.starts_with('-')
                {
                    exporting |= flags.contains('x');
                    skipped |= flags.contains('f') || flags.contains('n');
                } else if unquoted != "--" {
                    let target = unquoted
                        .split_once('=')
                        .map_or(unquoted.as_str(), |(name, _)| name);
                    targets.push(target.to_owned());
                }
            }
            CommandPrefixOrSuffixItem::AssignmentWord(assignment, _) => {
                let (AssignmentName::VariableName(target)
                | AssignmentName::ArrayElementName(target, _)) = &assignment.name;
                targets.push(target.clone());
            }
            CommandPrefixOrSuffixItem::IoRedirect(_)
            | CommandPrefixOrSuffixItem::ProcessSubstitution(..) => {}
        }
    }
    if exporting && !skipped {
        targets
    } else {
        Vec::new()
    }
}
