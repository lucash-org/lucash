//! Default GitHub Actions runner environment variables and static matrix analysis.

use std::collections::BTreeSet;

use super::{
    expressions::Scrubbed,
    parse::Node,
    remap::LineMap,
    shell::{Dialect, Errexit},
};
use crate::Diagnostic;

/// How a step's working directory was configured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum WorkingDir {
    WorkspaceRoot,
    Static(String),
    Dynamic,
}

/// One extracted embedded shell script from a YAML file.
#[derive(Debug, Clone)]
pub(super) struct ExtractedScript {
    pub(super) dialect: Dialect,
    pub(super) errexit: Errexit,
    pub(super) scrubbed: Scrubbed,
    pub(super) line_map: LineMap,
    pub(super) env_names: BTreeSet<String>,
    pub(super) working_dir: WorkingDir,
}

/// Complete extraction result for a YAML file.
pub(super) struct Extraction {
    pub(super) scripts: Vec<ExtractedScript>,
    pub(super) diagnostics: Vec<Diagnostic>,
    pub(super) fatal_error: Option<Diagnostic>,
}

impl Extraction {
    pub(super) fn fatal(diag: Diagnostic) -> Self {
        Self {
            scripts: Vec::new(),
            diagnostics: vec![diag.clone()],
            fatal_error: Some(diag),
        }
    }
}

const RUNNER_ENV: &[&str] = &[
    "CI",
    "GITHUB_ACTION",
    "GITHUB_ACTION_PATH",
    "GITHUB_ACTION_REPOSITORY",
    "GITHUB_ACTIONS",
    "GITHUB_ACTOR",
    "GITHUB_ACTOR_ID",
    "GITHUB_API_URL",
    "GITHUB_BASE_REF",
    "GITHUB_ENV",
    "GITHUB_EVENT_NAME",
    "GITHUB_EVENT_PATH",
    "GITHUB_GRAPHQL_URL",
    "GITHUB_HEAD_REF",
    "GITHUB_JOB",
    "GITHUB_OUTPUT",
    "GITHUB_PATH",
    "GITHUB_REF",
    "GITHUB_REF_NAME",
    "GITHUB_REF_PROTECTED",
    "GITHUB_REF_TYPE",
    "GITHUB_REPOSITORY",
    "GITHUB_REPOSITORY_ID",
    "GITHUB_REPOSITORY_OWNER",
    "GITHUB_REPOSITORY_OWNER_ID",
    "GITHUB_RETENTION_DAYS",
    "GITHUB_RUN_ATTEMPT",
    "GITHUB_RUN_ID",
    "GITHUB_RUN_NUMBER",
    "GITHUB_SERVER_URL",
    "GITHUB_SHA",
    "GITHUB_STEP_SUMMARY",
    "GITHUB_TRIGGERING_ACTOR",
    "GITHUB_WORKFLOW",
    "GITHUB_WORKFLOW_REF",
    "GITHUB_WORKFLOW_SHA",
    "GITHUB_WORKSPACE",
    "RUNNER_ARCH",
    "RUNNER_DEBUG",
    "RUNNER_ENVIRONMENT",
    "RUNNER_NAME",
    "RUNNER_OS",
    "RUNNER_TEMP",
    "RUNNER_TOOL_CACHE",
];

/// Returns the default environment variables injected by GitHub Actions runners.
pub(super) fn default_runner_env() -> BTreeSet<String> {
    RUNNER_ENV.iter().map(|name| (*name).to_owned()).collect()
}

/// Collects `strategy.matrix` keys whose every value in the workflow definition
/// is a static, shell-metacharacter-free literal.
pub(super) fn safe_matrix_keys(job: &Node) -> BTreeSet<String> {
    let Some(matrix) = job
        .get("strategy")
        .and_then(|strategy| strategy.get("matrix"))
        .and_then(Node::as_map)
    else {
        return BTreeSet::new();
    };
    let mut safe = BTreeSet::new();
    let mut unsafe_keys = BTreeSet::new();
    for (key_node, val_node) in matrix {
        let Some(key) = key_node.as_str() else {
            return BTreeSet::new();
        };
        if key.contains("${{") {
            return BTreeSet::new();
        }
        if key == "exclude" {
            continue;
        }
        if key == "include" {
            if !inspect_include(val_node, &mut safe, &mut unsafe_keys) {
                return BTreeSet::new();
            }
            continue;
        }
        inspect_axis(key, val_node, &mut safe, &mut unsafe_keys);
    }
    safe.retain(|key| !unsafe_keys.contains(key));
    safe
}

fn inspect_axis(
    key: &str,
    val_node: &Node,
    safe: &mut BTreeSet<String>,
    unsafe_keys: &mut BTreeSet<String>,
) {
    let lower = key.to_ascii_lowercase();
    let Some(items) = val_node.as_seq() else {
        unsafe_keys.insert(lower);
        return;
    };
    if items.is_empty() {
        unsafe_keys.insert(lower);
        return;
    }
    if items
        .iter()
        .all(|item| item.as_str().is_some_and(is_static_safe_value))
    {
        safe.insert(lower);
    } else {
        unsafe_keys.insert(lower);
    }
}

fn inspect_include(
    include_node: &Node,
    safe: &mut BTreeSet<String>,
    unsafe_keys: &mut BTreeSet<String>,
) -> bool {
    let Some(items) = include_node.as_seq() else {
        return false;
    };
    for item in items {
        let Some(entries) = item.as_map() else {
            return false;
        };
        for (key_node, val_node) in entries {
            let Some(key) = key_node.as_str() else {
                return false;
            };
            if key.contains("${{") {
                return false;
            }
            let lower = key.to_ascii_lowercase();
            if val_node.as_str().is_some_and(is_static_safe_value) {
                safe.insert(lower);
            } else {
                unsafe_keys.insert(lower);
            }
        }
    }
    true
}

/// Reads a `defaults.run.<field>` scalar string from a workflow or job node.
pub(super) fn default_run_field<'node>(node: &'node Node, field: &str) -> Option<&'node str> {
    node.get("defaults")
        .and_then(|defaults| defaults.get("run"))
        .and_then(|run| run.get(field))
        .and_then(Node::as_str)
}

/// Collects mapping keys from an `env:` node.
pub(super) fn collect_env(node: Option<&Node>) -> BTreeSet<String> {
    let Some(entries) = node.and_then(Node::as_map) else {
        return BTreeSet::new();
    };
    entries
        .iter()
        .filter_map(|(key, _)| key.as_str().map(str::to_owned))
        .collect()
}

/// Formats `[gha-script-injection]` diagnostics for all findings in `scrubbed`.
pub(super) fn injection_diagnostics(
    file: &str,
    scrubbed: &super::expressions::Scrubbed,
    line_map: &super::remap::LineMap,
) -> Vec<crate::Diagnostic> {
    let empty = BTreeSet::new();
    scrubbed
        .findings
        .iter()
        .map(|injection| {
            let (yaml_line, yaml_col) =
                line_map.map_position(injection.line, injection.column, &empty);
            let message = format!(
                "[gha-script-injection] `${{{{ {} }}}}` is interpolated before the shell parses this script. Pass it via step `env:` and quote `\"$VAR\"` instead",
                injection.expression
            );
            crate::Diagnostic::at(file, yaml_line, yaml_col, message)
        })
        .collect()
}

fn is_static_safe_value(value: &str) -> bool {
    !value.is_empty()
        && !value.contains("${{")
        && value.chars().all(|ch| {
            ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-' | '/' | '@' | ':' | '+')
        })
}
