//! Combined, non-executing CI checks and parser-backed dialect discovery.

use std::path::Path;

use crate::{Diagnostic, Level, Mode, Script, audit, check_with_solver, verify_solver::Solver};

/// Classify by explicit file conventions or actual Lucash lowering, not regexes
/// over potentially quoted type examples.
pub fn dialect(path: &str, source: &str) -> &'static str {
    if explicit_lucash(path, source) || lucash_syntax::translate(source) != source {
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
    let mut lines = source.lines();
    let first = lines.next().unwrap_or_default();
    let directive = if let Some(shebang) = first.strip_prefix("#!") {
        if shebang
            .split_ascii_whitespace()
            .any(|word| word.rsplit('/').next() == Some("lucash"))
        {
            return true;
        }
        lines.next().unwrap_or_default()
    } else {
        first
    };
    directive.trim().starts_with("# typed:")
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
    let mut findings = check_with_solver(
        &Script {
            name: path,
            path: Path::new(path),
            source,
            floor: level,
            packages: Mode::ReadOnly,
        },
        solver,
    );
    if !crate::declaration_file::is_declaration_file(Path::new(path)) {
        let lowered = lucash_syntax::translate(source);
        findings.extend(source_audit(path, source, &lowered));
    }
    findings.sort();
    findings.dedup();
    findings
}

fn source_audit(path: &str, source: &str, lowered: &str) -> Vec<Diagnostic> {
    let original: Vec<_> = source.lines().collect();
    let translated: Vec<_> = lowered.lines().collect();
    audit::check(path, lowered)
        .into_iter()
        .map(|diagnostic| {
            if let Some(line) = diagnostic.line()
                && original.get(line.saturating_sub(1)) != translated.get(line.saturating_sub(1))
            {
                return diagnostic.moved_to(line, 1);
            }
            diagnostic
        })
        .collect()
}
