//! Path and schema classification for GitHub Actions YAML files.

use std::path::Path;

use super::{
    parse::Node,
    shell::{ImplicitShell, JobHost},
};

/// Supported GitHub Actions YAML document kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TargetKind {
    Workflow,
    CompositeAction,
    NonCompositeAction,
    Unrecognized,
}

/// Classifies a parsed YAML document by path convention and top-level structure.
pub(super) fn classify(file: &str, root: &Node) -> TargetKind {
    if is_workflow_path(file) {
        return TargetKind::Workflow;
    }
    if is_action_path(file) {
        return if is_composite(root) {
            TargetKind::CompositeAction
        } else {
            TargetKind::NonCompositeAction
        };
    }
    if is_composite(root) {
        return TargetKind::CompositeAction;
    }
    if root.get("jobs").is_some() && root.get("on").is_some() {
        return TargetKind::Workflow;
    }
    TargetKind::Unrecognized
}

/// Returns `true` when `path` is a direct child of `.github/workflows/`.
pub(super) fn is_workflow_path(path: &str) -> bool {
    let normalized = path.replace('\\', "/");
    let rest = normalized.strip_prefix(".github/workflows/").or_else(|| {
        normalized
            .rsplit_once("/.github/workflows/")
            .map(|(_, tail)| tail)
    });
    rest.is_some_and(|name| !name.is_empty() && !name.contains('/'))
}

/// Builds the extraction result for an empty YAML file.
pub(super) fn empty_document(file: &str) -> super::context::Extraction {
    if is_workflow_path(file) {
        let diag = crate::Diagnostic::in_file(file, "invalid YAML: empty workflow file".to_owned());
        return super::context::Extraction {
            scripts: Vec::new(),
            diagnostics: vec![diag.clone()],
            fatal_error: Some(diag),
        };
    }
    super::context::Extraction {
        scripts: Vec::new(),
        diagnostics: Vec::new(),
        fatal_error: None,
    }
}

/// Returns `true` if a step `if:` expression unambiguously restricts execution to Windows.
pub(super) fn is_windows_only_condition(
    condition: Option<&str>,
    runner_matrix: Option<&str>,
) -> bool {
    let Some(raw) = condition else {
        return false;
    };
    let compact: String = raw
        .to_ascii_lowercase()
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    let body = compact
        .strip_prefix("${{")
        .and_then(|rest| rest.strip_suffix("}}"))
        .unwrap_or(compact.as_str());
    if body.contains('!')
        || body.contains("||")
        || body.contains("==false")
        || body.contains("false==")
    {
        return false;
    }
    is_windows_conjunction(body, runner_matrix, 0)
}

fn is_windows_conjunction(text: &str, runner_matrix: Option<&str>, depth: usize) -> bool {
    if depth >= 16 {
        return false;
    }
    let inner = strip_outer_parens(text);
    let terms = split_top_level_and(inner);
    if terms.len() > 1 {
        return terms
            .into_iter()
            .any(|term| is_windows_conjunction(term, runner_matrix, depth.saturating_add(1)));
    }
    is_windows_term(inner, runner_matrix)
}

fn split_top_level_and(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut terms = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut idx = 0usize;
    while idx < bytes.len() {
        let byte = bytes.get(idx).copied();
        if byte == Some(b'(') {
            depth = depth.saturating_add(1);
        } else if byte == Some(b')') {
            depth = depth.saturating_sub(1);
        } else if depth == 0 && byte == Some(b'&') && bytes.get(idx + 1) == Some(&b'&') {
            if let Some(slice) = text.get(start..idx) {
                terms.push(slice);
            }
            idx += 2;
            start = idx;
            continue;
        }
        idx += 1;
    }
    if let Some(tail) = text.get(start..) {
        terms.push(tail);
    }
    terms
}

fn is_windows_term(inner: &str, runner_matrix: Option<&str>) -> bool {
    if matches!(
        inner,
        "runner.os=='windows'" | "startswith(runner.os,'windows')"
    ) {
        return true;
    }
    let Some(field) = runner_matrix else {
        return false;
    };
    if inner == format!("startswith({field},'windows')")
        || inner == format!("contains({field},'windows')")
    {
        return true;
    }
    let prefix = format!("{field}=='windows");
    inner
        .strip_prefix(&prefix)
        .is_some_and(|rest| rest.ends_with('\'') && !rest.contains("=="))
}

/// Extracts the `matrix.<path>` key when a job's `runs-on:` directly selects
/// its runner via a single `${{ matrix.<path> }}` expression.
pub(super) fn runs_on_matrix_key(runs_on: Option<&Node>) -> Option<String> {
    let raw = runs_on?.as_str()?.trim();
    let inner = raw.strip_prefix("${{")?.strip_suffix("}}")?.trim();
    let lower = inner.to_ascii_lowercase();
    let suffix = lower.strip_prefix("matrix.")?;
    if !suffix.is_empty()
        && suffix
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
    {
        Some(lower)
    } else {
        None
    }
}

fn strip_outer_parens(mut text: &str) -> &str {
    while let Some(inner) = text
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
    {
        if !has_balanced_parens(inner) {
            break;
        }
        text = inner;
    }
    text
}

fn has_balanced_parens(text: &str) -> bool {
    let mut depth = 0usize;
    for ch in text.chars() {
        if ch == '(' {
            depth = depth.saturating_add(1);
        } else if ch == ')' {
            let Some(next) = depth.checked_sub(1) else {
                return false;
            };
            depth = next;
        }
    }
    depth == 0
}

/// Infers the default GitHub Actions shell when `shell:` is omitted in a workflow job.
pub(super) fn implicit_from_runs_on(runs_on: Option<&Node>, host: JobHost) -> ImplicitShell {
    if matches!(host, JobHost::Container) {
        return ImplicitShell::Sh;
    }
    let mut labels = Vec::new();
    if let Some(node) = runs_on {
        collect_labels(node, &mut labels);
    }
    if labels.is_empty() {
        return ImplicitShell::AmbiguousBash;
    }
    let mut has_windows = false;
    let mut has_unix = false;
    let mut has_dynamic = false;
    for label in labels {
        let lower = label.trim().to_ascii_lowercase();
        if lower.contains("${{") {
            has_dynamic = true;
        } else if lower.contains("windows") {
            has_windows = true;
        } else if lower.contains("ubuntu") || lower.contains("macos") || lower.contains("linux") {
            has_unix = true;
        }
    }
    if has_windows && !has_unix && !has_dynamic {
        ImplicitShell::WindowsPwsh
    } else if has_dynamic && !has_unix {
        ImplicitShell::AmbiguousBash
    } else {
        ImplicitShell::Bash
    }
}

fn collect_labels<'node>(node: &'node Node, labels: &mut Vec<&'node str>) {
    if let Some(text) = node.as_str() {
        labels.push(text);
        return;
    }
    if let Some(items) = node.as_seq() {
        for item in items {
            if let Some(text) = item.as_str() {
                labels.push(text);
            }
        }
        return;
    }
    if let Some(inner) = node.get("labels") {
        collect_labels(inner, labels);
    }
}

fn is_composite(root: &Node) -> bool {
    root.get("runs")
        .and_then(|runs| runs.get("using"))
        .and_then(Node::as_str)
        .is_some_and(|using| using.eq_ignore_ascii_case("composite"))
}

fn is_action_path(path: &str) -> bool {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name.eq_ignore_ascii_case("action.yml") || name.eq_ignore_ascii_case("action.yaml")
        })
}
