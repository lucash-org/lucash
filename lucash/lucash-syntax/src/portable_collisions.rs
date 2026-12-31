//! Collision checks for portable Bash `const` and `local` declarations.

use std::collections::{BTreeMap, BTreeSet};

use crate::portable::Error;

/// Facts gathered while lowering lines for the portable target.
#[derive(Default)]
pub struct Metadata {
    /// One-based line number to the names of lowered `const`/`readonly`
    /// declarations on that line.
    pub const_lines: BTreeMap<usize, BTreeSet<String>>,
    /// Exact generated local names for status initializers, whose guarded
    /// declaration has a dynamically constructed assignment argument.
    pub status_lines: BTreeMap<usize, BTreeSet<String>>,
    /// Unique initial associative declarations and their one-based source line.
    pub record_lines: BTreeMap<String, usize>,
    /// Exact line and iterator of a loop with a folded literal word list.
    pub folded_loops: BTreeMap<usize, String>,
    /// Names declared as portable string arrays or rest parameters.
    pub array_names: BTreeSet<String>,
    /// Names bound as parameters of typed functions.
    pub param_names: BTreeSet<String>,
    /// Names declared as mutable typed `string` scalars.
    pub scalar_vars: BTreeSet<String>,
}

/// Recorded `const` and `local` declarations plus call edges for collision
/// checking.
#[derive(Default)]
pub struct Scopes {
    /// Declared `const` names and lines per scope (`None` is top-level).
    pub consts: BTreeMap<Option<String>, BTreeMap<String, usize>>,
    /// Declared `local`/`declare`/`typeset` names and lines per function.
    pub locals: BTreeMap<String, BTreeMap<String, usize>>,
    /// Function call graph edges (`caller -> callees`).
    pub calls: BTreeMap<String, BTreeSet<String>>,
}

/// Validates and records a lowered `const` or `readonly` declaration of `name`
/// at `line`.
pub fn record_const(
    meta: &Metadata,
    scopes: &mut Scopes,
    scope: (&Option<String>, usize),
    decl: (&str, usize),
) -> Result<(), Error> {
    let (name, line) = decl;
    if !meta
        .const_lines
        .get(&line)
        .is_some_and(|names| names.contains(name))
    {
        return Ok(());
    }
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
    if scopes
        .consts
        .entry(scope.0.clone())
        .or_default()
        .insert(name.to_owned(), line)
        .is_some()
    {
        return Err(Error::at(
            line,
            "redeclaring const in the same scope is not supported by the Bash target",
        ));
    }
    Ok(())
}

/// Rejects `const` and `local` declarations that would fail on readonly
/// re-entry or shadowing in Bash: local `const`/`local` shadowing a top-level
/// `const`, recursive functions containing a `const`, and callees declaring a
/// `const` or `local` with the same name as an active caller's `const`.
pub fn check_const_collisions(scopes: &Scopes) -> Result<(), Error> {
    check_global_local_shadowing(scopes)?;
    for (scope, consts) in &scopes.consts {
        let Some(function) = scope else {
            continue;
        };
        check_function_consts(function, consts, scopes)?;
    }
    Ok(())
}

fn check_global_local_shadowing(scopes: &Scopes) -> Result<(), Error> {
    let Some(globals) = scopes.consts.get(&None) else {
        return Ok(());
    };
    for locals in scopes.locals.values() {
        if let Some(&line) = globals.keys().find_map(|name| locals.get(name)) {
            return Err(Error::at(
                line,
                "local variable cannot shadow a top-level const in the Bash target",
            ));
        }
    }
    Ok(())
}

fn check_function_consts(
    function: &str,
    consts: &BTreeMap<String, usize>,
    scopes: &Scopes,
) -> Result<(), Error> {
    if let Some(&line) = scopes
        .consts
        .get(&None)
        .into_iter()
        .flat_map(BTreeMap::keys)
        .find_map(|name| consts.get(name))
    {
        return Err(Error::at(
            line,
            "local const cannot shadow a top-level const in the Bash target",
        ));
    }
    let reachable = reachable_functions(function, &scopes.calls);
    if reachable.contains(function)
        && let Some(&line) = consts.values().next()
    {
        return Err(Error::at(
            line,
            "const inside a recursive function is not supported by the Bash target",
        ));
    }
    check_callee_shadowing(consts, &reachable, scopes)
}

fn check_callee_shadowing(
    caller_consts: &BTreeMap<String, usize>,
    reachable: &BTreeSet<&str>,
    scopes: &Scopes,
) -> Result<(), Error> {
    for callee in reachable {
        if let Some(&line) = scopes
            .consts
            .get(&Some((*callee).to_owned()))
            .into_iter()
            .flat_map(BTreeMap::iter)
            .find_map(|(name, line)| caller_consts.contains_key(name).then_some(line))
        {
            return Err(Error::at(
                line,
                "const cannot shadow an active caller const in the Bash target",
            ));
        }
        if let Some(&line) = scopes
            .locals
            .get(*callee)
            .into_iter()
            .flat_map(BTreeMap::iter)
            .find_map(|(name, line)| caller_consts.contains_key(name).then_some(line))
        {
            return Err(Error::at(
                line,
                "local variable cannot shadow an active caller const in the Bash target",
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
