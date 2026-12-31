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

/// Returns `true` if a step `if:` expression restricts execution to Windows.
pub(super) fn is_windows_only_condition(condition: Option<&str>) -> bool {
    let Some(raw) = condition else {
        return false;
    };
    let compact: String = raw
        .to_ascii_lowercase()
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    if compact.contains("!=") || compact.contains("||") {
        return false;
    }
    compact.contains("runner.os=='windows'")
        || compact.contains("matrix.os=='windows")
        || compact.contains("startswith(matrix.os,'windows'")
        || compact.contains("contains(matrix.os,'windows'")
        || compact.contains("startswith(runner.os,'windows'")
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
