//! Combined, non-executing CI checks and parser-backed dialect discovery.

use std::{collections::BTreeSet, path::Path};

use crate::{
    Diagnostic, Level, Mode, Script, audit, check_with_environment, verify_solver::Solver,
};

mod dependencies;
mod nested;
pub mod shebang;
mod sources;

/// Classify by explicit file conventions or actual Lucash lowering, not regexes
/// over potentially quoted type examples.
pub fn dialect(path: &str, source: &str) -> &'static str {
    if explicit_lucash(path, source) || language_extension(source, 0) {
        "lucash"
    } else {
        "bash"
    }
}

fn explicit_lucash(path: &str, source: &str) -> bool {
    if Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("lsh"))
    {
        return true;
    }
    source
        .lines()
        .next()
        .and_then(|first| first.strip_prefix("#!"))
        .is_some_and(shebang::lucash)
}

fn language_extension(source: &str, depth: usize) -> bool {
    if depth >= 32 {
        return false;
    }
    if lucash_syntax::translate(source) != source {
        return true;
    }
    brush_parser::lucash::enable_json_transform();
    let Ok(program) = crate::parse(source) else {
        return false;
    };
    let found = crate::calls::walk(&program);
    crate::words::all_words(&found)
        .iter()
        .any(|word| extended_word(&word.value, depth + 1))
}

fn extended_word(word: &str, depth: usize) -> bool {
    if depth >= 32 {
        return false;
    }
    crate::expansions::has_json_transform(word)
        || crate::expansions::substitutions(word)
            .iter()
            .any(|text| language_extension(text, depth))
        || crate::expansions::conditional_words(word)
            .iter()
            .any(|text| extended_word(text, depth + 1))
}

/// Audit the original Bash or lowered Lucash, then check types in the
/// original source. Lowering preserves line numbers; on rewritten lines
/// point at the source line rather than inventing a source column.
pub fn check(
    path: &str,
    source: &str,
    level: Level,
    solver: Option<&mut Solver>,
) -> Vec<Diagnostic> {
    if crate::yaml::is_yaml_path(path) {
        return crate::yaml::check(path, source, level, solver);
    }
    let script = Script {
        name: path,
        path: Path::new(path),
        source,
        floor: level,
        packages: Mode::ReadOnly,
    };
    check_with_env(&script, &BTreeSet::new(), solver)
}

/// Runs the combined CI check with pre-declared environment variable names.
pub fn check_with_env(
    script: &Script<'_>,
    inherited: &BTreeSet<String>,
    mut solver: Option<&mut Solver>,
) -> Vec<Diagnostic> {
    let path = script.name;
    let source = script.source;
    let mut findings = check_with_environment(script, solver.as_deref_mut(), inherited);
    if !crate::declaration_file::is_declaration_file(script.path) {
        let lowered = lucash_syntax::translate(source);
        findings.extend(remap(
            path,
            source,
            &lowered,
            dependencies::check(script, &lowered),
        ));
        findings.extend(remap(
            path,
            source,
            &lowered,
            nested::check(script, &lowered, inherited, solver),
        ));
        let type_failed = findings.iter().any(Diagnostic::is_error);
        findings.extend(
            source_audit(path, source, &lowered)
                .into_iter()
                .filter(|finding| !type_failed || finding.line().is_some()),
        );
    }
    findings.sort();
    findings.dedup();
    findings
}

fn source_audit(path: &str, source: &str, lowered: &str) -> Vec<Diagnostic> {
    remap(
        path,
        source,
        lowered,
        audit::check_lowered(path, source, lowered),
    )
}

fn remap(path: &str, source: &str, lowered: &str, diagnostics: Vec<Diagnostic>) -> Vec<Diagnostic> {
    let original: Vec<_> = source.lines().collect();
    let translated: Vec<_> = lowered.lines().collect();
    diagnostics
        .into_iter()
        .map(|diagnostic| {
            if diagnostic.file() == path
                && let Some(line) = diagnostic.line()
                && original.get(line.saturating_sub(1)) != translated.get(line.saturating_sub(1))
            {
                return diagnostic.moved_to(line, 1);
            }
            diagnostic
        })
        .collect()
}
