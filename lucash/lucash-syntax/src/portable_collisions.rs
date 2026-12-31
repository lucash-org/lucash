//! Collision and export helpers for portable Bash static checks.

use std::collections::{BTreeMap, BTreeSet};

use brush_parser::ast::{AssignmentName, CommandPrefixOrSuffixItem, SimpleCommand};

use crate::portable::Error;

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

/// Returns the variable names exported by `export`, `declare -x`, or
/// `typeset -x`.
pub fn exported_targets<'cmd>(command: &'cmd SimpleCommand, command_name: &str) -> Vec<&'cmd str> {
    let mut exporting = command_name == "export";
    let mut skipped = false;
    let mut targets = Vec::new();
    for item in command.suffix.iter().flat_map(|items| items.0.iter()) {
        match item {
            CommandPrefixOrSuffixItem::Word(word) => {
                if let Some(flags) = word.value.strip_prefix('-')
                    && !flags.starts_with('-')
                {
                    exporting |= flags.contains('x');
                    skipped |= flags.contains('f') || flags.contains('n');
                } else if word.value != "--" {
                    let target = word
                        .value
                        .split_once('=')
                        .map_or(word.value.as_str(), |(name, _)| name);
                    targets.push(target);
                }
            }
            CommandPrefixOrSuffixItem::AssignmentWord(assignment, _) => {
                let (AssignmentName::VariableName(target)
                | AssignmentName::ArrayElementName(target, _)) = &assignment.name;
                targets.push(target.as_str());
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
