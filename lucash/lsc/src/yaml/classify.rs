//! Path and schema classification for GitHub Actions YAML files.

use std::path::Path;

use super::parse::Node;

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
