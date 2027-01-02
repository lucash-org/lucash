use crate::{
    Diagnostic, Mode, Script, audit, check_with_solver, ci_check,
    options::{self, Check},
    verify_solver,
};
use std::{io::Write, path::Path};

/// Checks each file of the options. Returns the exit status: 0 without
/// errors, 1 when a file has errors or cannot be read.
pub fn check_files(
    options: &options::Options,
    output: &mut dyn Write,
    errors: &mut dyn Write,
) -> u8 {
    let mut status = 0;
    let mut solver = verify_solver::Solver::default();
    for path in &options.paths {
        match read(&options.check, path) {
            Ok(source) => {
                if matches!(options.check, Check::Dialect) {
                    let _ = writeln!(output, "{}", ci_check::dialect(path, &source));
                    continue;
                }
                if matches!(options.check, Check::ExtractYaml) {
                    status |= extract_yaml(path, &source, output, errors);
                    continue;
                }
                for diagnostic in check_file(&options.check, path, &source, &mut solver) {
                    let _ = writeln!(output, "{diagnostic}");
                    status |= u8::from(diagnostic.is_error());
                }
            }
            Err(error) => {
                let _ = writeln!(errors, "lsc: cannot read {path}: {error}");
                status = 1;
            }
        }
    }
    status
}

fn extract_yaml(path: &str, source: &str, output: &mut dyn Write, errors: &mut dyn Write) -> u8 {
    match crate::yaml::extract_json(path, source) {
        Ok(json) => {
            let _ = writeln!(output, "{json}");
            0
        }
        Err(message) => {
            let _ = writeln!(errors, "{message}");
            1
        }
    }
}

fn read(check: &Check, path: &str) -> std::io::Result<String> {
    if matches!(check, Check::Ci(..) | Check::Dialect | Check::ExtractYaml) {
        crate::read_source::regular(path)
    } else {
        std::fs::read_to_string(path)
    }
}

fn check_file(
    check: &Check,
    path: &str,
    source: &str,
    solver: &mut verify_solver::Solver,
) -> Vec<Diagnostic> {
    let (floor, solver) = match check {
        Check::Audit => return audit::check(path, source),
        Check::Ci(level, verify) => {
            return ci_check::check(path, source, *level, verify.then_some(solver));
        }
        Check::Dialect | Check::ExtractYaml => return Vec::new(),
        Check::Types(level) => (*level, None),
        Check::Verify(level) => (*level, Some(solver)),
    };
    check_with_solver(
        &Script {
            name: path,
            path: Path::new(path),
            source,
            floor,
            packages: Mode::ReadOnly,
        },
        solver,
    )
}

/// Emit a complete script only after source checking and lowering succeed.
/// All diagnostics go to stderr.
pub fn compile(options: &options::Options, output: &mut dyn Write, errors: &mut dyn Write) -> u8 {
    let Some(path) = options.paths.first() else {
        return 2;
    };
    let source = match std::fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) => {
            let _ = writeln!(errors, "lsc: cannot read {path}: {error}");
            return 1;
        }
    };
    let mut solver = verify_solver::Solver::default();
    let diagnostics = check_file(&options.check, path, &source, &mut solver);
    let failed = diagnostics.iter().any(Diagnostic::is_error);
    for diagnostic in diagnostics {
        let _ = writeln!(errors, "{diagnostic}");
    }
    if failed {
        return 1;
    }
    emit_bash((path, &source), options.runtime_checks, output, errors)
}

fn emit_bash(
    input: (&str, &str),
    runtime_checks: lucash_syntax::portable::RuntimeChecks,
    output: &mut dyn Write,
    errors: &mut dyn Write,
) -> u8 {
    let (path, source) = input;
    let result = if runtime_checks.erased() {
        lucash_syntax::portable::transpile_erased(source)
    } else {
        lucash_syntax::portable::transpile(source)
    };
    let bash = match result {
        Ok(bash) => bash,
        Err(error) => {
            let _ = writeln!(errors, "{path}:{}: error: {}", error.line, error.message);
            return 1;
        }
    };
    if let Err(error) = crate::parse(&bash) {
        let _ = writeln!(
            errors,
            "{path}: error: generated Bash could not be parsed: {error}"
        );
        return 1;
    }
    if let Err(error) = output
        .write_all(bash.as_bytes())
        .and_then(|()| output.flush())
    {
        let _ = writeln!(errors, "lsc: cannot write output: {error}");
        return 1;
    }
    0
}
