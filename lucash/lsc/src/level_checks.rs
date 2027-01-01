//! The checks of each level: the normal checks, then the strict and the
//! strong rules.

use std::collections::BTreeSet;

use lucash_syntax::TypedFunction;

use crate::{
    Diagnostic, Level, Script, aliases, basic, calls, commands, conditions, generated_names,
    imports, missing_exports, needs, numbers, packages, scope, strict, strong, substitutions,
};

/// Returns the checks of a translated program at a level.
pub fn normal_checks(
    script: &Script<'_>,
    found: &calls::Found<'_>,
    functions: &[TypedFunction],
    (level, inherited): (Level, &BTreeSet<String>),
) -> Vec<Diagnostic> {
    let file = script.name;
    let source = script.source;
    let commands = commands::load(script, found);
    let mut diagnostics = basic::basic_errors(script, found, functions, &commands);
    diagnostics.extend(commands.diagnostics);
    diagnostics.extend(needs::check(file, source));
    diagnostics.extend(conditions::check(file, source));
    diagnostics.extend(packages::check(script, found));
    diagnostics.extend(missing_exports::check(script, found));
    if level >= Level::Strict {
        diagnostics.extend(strict::check(script, found, functions, inherited));
    }
    if level >= Level::Strong {
        diagnostics.extend(strong_errors(script, found, functions));
    }
    diagnostics
}

/// Returns the errors of the strong rules.
fn strong_errors(
    script: &Script<'_>,
    found: &calls::Found<'_>,
    functions: &[TypedFunction],
) -> Vec<Diagnostic> {
    let names = strong::Names {
        numbers: scope::Scopes::new(found, functions, &aliases::collect(script, found).0),
        blocks: numbers::block_names(found, functions),
    };
    let mut diagnostics = strong::check(script.name, found, &names);
    diagnostics.extend(substitutions::check(script.name, found, &names));
    diagnostics.extend(imports::check(script, found));
    diagnostics
}

/// Returns the checks of the source text at a level. A strict or strong
/// file cannot write the names of the code that lucash makes.
pub fn source_checks(file: &str, source: &str, level: Level) -> Vec<Diagnostic> {
    if level < Level::Strict {
        return Vec::new();
    }
    generated_names::check(file, source)
}
