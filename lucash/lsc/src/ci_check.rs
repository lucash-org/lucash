//! Combined, non-executing CI checks and parser-backed dialect discovery.

use std::path::Path;

use crate::{Diagnostic, Level, Mode, Script, audit, check_with_solver, verify_solver::Solver};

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
        .is_some_and(lucash_shebang)
}

fn lucash_shebang(shebang: &str) -> bool {
    let mut words = shebang.split_ascii_whitespace();
    let Some(first) = words.next() else {
        return false;
    };
    match executable(first) {
        "lucash" => true,
        "env" => env_interpreter(&mut words).is_some_and(|word| executable(word) == "lucash"),
        "with-contenv" => words
            .next()
            .is_some_and(|word| executable(word) == "lucash"),
        _ => false,
    }
}

fn env_interpreter<'a>(words: &mut impl Iterator<Item = &'a str>) -> Option<&'a str> {
    while let Some(word) = words.next() {
        if matches!(word, "-u" | "--unset" | "-C" | "--chdir") {
            words.next()?;
            continue;
        }
        if word == "--" {
            return words.next();
        }
        if let Some(split) = word.strip_prefix("-S").filter(|text| !text.is_empty()) {
            return Some(split);
        }
        if let Some(split) = word.strip_prefix("--split-string=") {
            return Some(split);
        }
        if !word.starts_with('-') && !word.contains('=') {
            return Some(word);
        }
    }
    None
}

fn executable(word: &str) -> &str {
    word.trim_matches(['\'', '"'])
        .rsplit('/')
        .next()
        .unwrap_or(word)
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
    let script = Script {
        name: path,
        path: Path::new(path),
        source,
        floor: level,
        packages: Mode::ReadOnly,
    };
    let mut findings = check_with_solver(&script, solver);
    if !crate::declaration_file::is_declaration_file(Path::new(path)) {
        let lowered = lucash_syntax::translate(source);
        findings.extend(remap(
            source,
            &lowered,
            ci_dependency_errors(&script, &lowered),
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

/// CI must not claim a successful type check when a resolved module cannot
/// actually be read. Keep ordinary lsc's existing best-effort import policy.
fn ci_dependency_errors(script: &Script<'_>, lowered: &str) -> Vec<Diagnostic> {
    let Ok(program) = crate::parse(lowered) else {
        return Vec::new();
    };
    let found = crate::calls::walk(&program);
    crate::modules::imports(&found)
        .iter()
        .filter_map(|import| {
            let module = crate::modules::resolved_module(script, &import.specifier).ok()?;
            let lucash_lv::resolve::ResolvedModule::Script(path) = module else {
                return None;
            };
            let error = crate::read_source::regular(path).err()?;
            let reason = if error.kind() == std::io::ErrorKind::NotFound {
                "the file does not exist".to_owned()
            } else {
                error.to_string()
            };
            crate::strong::at_word(
                script.name,
                import.word,
                format!("cannot import \"{}\": {reason}", import.specifier),
            )
        })
        .collect()
}

fn source_audit(path: &str, source: &str, lowered: &str) -> Vec<Diagnostic> {
    remap(source, lowered, audit::check_lowered(path, source, lowered))
}

fn remap(source: &str, lowered: &str, diagnostics: Vec<Diagnostic>) -> Vec<Diagnostic> {
    let original: Vec<_> = source.lines().collect();
    let translated: Vec<_> = lowered.lines().collect();
    diagnostics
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
