//! Embedded YAML script extraction, security checks, and CI integration.

use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
};

use crate::{Diagnostic, Level, Mode, Script, ci_check, verify_solver::Solver};

mod budget;
mod classify;
mod context;
mod expr_rules;
mod expressions;
mod github;
mod node;
mod parse;
mod remap;
mod shell;
#[cfg(test)]
mod tests;
mod trigger_commands;
mod trigger_nested;
mod trigger_rules;
mod trigger_shell;
mod triggers;

/// Returns `true` if `path` has a `.yml` or `.yaml` extension.
pub fn is_yaml_path(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("yml") || ext.eq_ignore_ascii_case("yaml"))
}

/// Checks embedded shell scripts, expression injections, and dangerous triggers
/// in a GitHub Actions workflow or composite action YAML file.
pub fn check(
    path: &str,
    source: &str,
    level: Level,
    mut solver: Option<&mut Solver>,
) -> Vec<Diagnostic> {
    let extraction = github::extract(path, source);
    let mut findings = extraction.diagnostics;
    for script in &extraction.scripts {
        findings.extend(check_extracted(path, script, level, solver.as_deref_mut()));
    }
    findings.sort();
    findings.dedup();
    findings
}

fn check_extracted(
    path: &str,
    extracted: &context::ExtractedScript,
    level: Level,
    solver: Option<&mut Solver>,
) -> Vec<Diagnostic> {
    let mut findings = Vec::new();
    let uses_lucash =
        ci_check::dialect("__lucash_yaml_step.sh", &extracted.scrubbed.text) == "lucash";
    if uses_lucash && !matches!(extracted.dialect, shell::Dialect::Lucash) {
        let dialect = extracted.dialect.as_str();
        findings.push(Diagnostic::at(
            path,
            extracted.line_map.first_line(),
            1,
            format!(
                "[gha-shell-mismatch] step uses Lucash syntax, but its shell is `{dialect}`; set `shell: lucash {{0}}` or write plain `{dialect}`"
            ),
        ));
    }
    let resolved_path = script_path(path, &extracted.working_dir);
    let script = Script {
        name: path,
        path: &resolved_path,
        source: &extracted.scrubbed.text,
        floor: level,
        packages: Mode::ReadOnly,
    };
    let raw = ci_check::check_with_env(&script, &extracted.env_names, solver);
    let dynamic_dir = matches!(extracted.working_dir, context::WorkingDir::Dynamic);
    for diagnostic in raw {
        if dynamic_dir && is_relative_import_error(&diagnostic) {
            continue;
        }
        findings.push(
            extracted
                .line_map
                .remap(path, diagnostic, &extracted.scrubbed.lines),
        );
    }
    findings
}

fn is_relative_import_error(diagnostic: &Diagnostic) -> bool {
    let text = diagnostic.to_string();
    text.contains("cannot import \"./") || text.contains("cannot import \"../")
}

fn script_path(yaml_path: &str, working_dir: &context::WorkingDir) -> PathBuf {
    let base = workspace_root(yaml_path);
    let dir = match working_dir {
        context::WorkingDir::Static(sub) => base.join(sub),
        context::WorkingDir::WorkspaceRoot | context::WorkingDir::Dynamic => base,
    };
    dir.join("__lucash_yaml_step.sh")
}

fn workspace_root(yaml_path: &str) -> PathBuf {
    if classify::is_workflow_path(yaml_path)
        && let Some(root) = Path::new(yaml_path)
            .parent()
            .and_then(Path::parent)
            .and_then(Path::parent)
    {
        return if root.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            root.to_path_buf()
        };
    }
    PathBuf::from(".")
}

/// Extracts supported embedded scripts from a YAML file as JSON for external tools
/// such as `ShellCheck`.
pub fn extract_json(path: &str, source: &str) -> Result<String, String> {
    let extraction = github::extract(path, source);
    if let Some(error) = extraction.fatal_error {
        return Err(error.to_string());
    }
    let mut output = String::from("{\"scripts\":[");
    for (index, script) in extraction.scripts.iter().enumerate() {
        if index > 0 {
            output.push(',');
        }
        write_script_json(&mut output, script);
    }
    output.push_str("]}");
    Ok(output)
}

fn write_script_json(output: &mut String, script: &context::ExtractedScript) {
    let is_lucash = matches!(script.dialect, shell::Dialect::Lucash)
        || ci_check::dialect("__lucash_yaml_step.sh", &script.scrubbed.text) == "lucash";
    let errexit = matches!(script.errexit, shell::Errexit::DefaultOn);
    let _ = write!(
        output,
        "{{\"dialect\":\"{}\",\"is_lucash\":{},\"default_errexit\":{},\"scrubbed\":",
        script.dialect.as_str(),
        is_lucash,
        errexit
    );
    write_json_string(output, &script.scrubbed.text);
    output.push_str(",\"line_map\":");
    write_usize_array(output, &script.line_map.lines);
    output.push_str(",\"column_offsets\":[");
    write_column_offsets(output, script);
    output.push_str("],\"scrubbed_lines\":");
    let scrubbed_vec: Vec<usize> = script.scrubbed.lines.iter().copied().collect();
    write_usize_array(output, &scrubbed_vec);
    output.push_str(",\"scrubbed_spans\":[");
    for (idx, span) in script.scrubbed.spans.iter().enumerate() {
        if idx > 0 {
            output.push(',');
        }
        let _ = write!(
            output,
            "[{},{},{}]",
            span.line, span.start_col, span.end_col
        );
    }
    output.push_str("],\"env_names\":[");
    for (idx, name) in script.env_names.iter().enumerate() {
        if idx > 0 {
            output.push(',');
        }
        write_json_string(output, name);
    }
    output.push_str("]}");
}

fn write_usize_array(output: &mut String, values: &[usize]) {
    output.push('[');
    for (idx, val) in values.iter().enumerate() {
        if idx > 0 {
            output.push(',');
        }
        let _ = write!(output, "{val}");
    }
    output.push(']');
}

fn write_column_offsets(output: &mut String, script: &context::ExtractedScript) {
    for (idx, offset) in script.line_map.column_offsets.iter().enumerate() {
        if idx > 0 {
            output.push(',');
        }
        let line_no = idx.saturating_add(1);
        if script.scrubbed.lines.contains(&line_no) {
            output.push_str("null");
        } else if let Some(col) = offset {
            let _ = write!(output, "{col}");
        } else {
            output.push_str("null");
        }
    }
}

fn write_json_string(output: &mut String, text: &str) {
    output.push('"');
    for ch in text.chars() {
        match ch {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            control if control < '\u{20}' => {
                let code = u32::from(control);
                let _ = write!(output, "\\u{code:04x}");
            }
            other => output.push(other),
        }
    }
    output.push('"');
}
