//! Pure predicates for dangerous GitHub Actions trigger detection.

use std::collections::BTreeSet;

use super::parse::Node;

pub(super) fn untrusted_env_vars(node: Option<&Node>) -> BTreeSet<String> {
    let Some(entries) = node.and_then(Node::as_map) else {
        return BTreeSet::new();
    };
    entries
        .iter()
        .filter_map(|(key, val)| {
            let name = key.as_str()?;
            val.as_str()
                .is_some_and(is_untrusted_ref)
                .then(|| name.to_ascii_lowercase())
        })
        .collect()
}

pub(super) fn is_action(lower: &str, name: &str) -> bool {
    lower == name || lower.starts_with(&format!("{name}@"))
}

pub(super) fn has_external_run_target(step: &Node) -> bool {
    let Some(with) = step.get("with") else {
        return false;
    };
    if let Some(run_id) = with.get_ci("run-id").or_else(|| with.get_ci("run_id")) {
        return run_id
            .as_str()
            .is_none_or(|val| expr_inner(&val.to_ascii_lowercase()) != Some("github.run_id"));
    }
    ["workflow", "commit", "pr", "branch"]
        .iter()
        .any(|key| with.get_ci(key).is_some())
}

pub(super) fn script_downloads_artifact(step: &Node) -> bool {
    step.get("with")
        .and_then(|with| with.get_ci("script"))
        .and_then(Node::as_str)
        .is_some_and(|script| script.to_ascii_lowercase().contains("downloadartifact"))
}

pub(super) fn run_checks_out_untrusted(text: &str, untrusted_env: &BTreeSet<String>) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.contains("gh pr checkout")
        || ((lower.contains("git fetch") || lower.contains("git pull")) && lower.contains("pull/"))
    {
        return true;
    }
    if !lower.contains("git checkout") && !lower.contains("git switch") {
        return false;
    }
    lower.contains("pull_request.head")
        || lower.contains("head_ref")
        || lower.contains("workflow_run.head")
        || lower.contains("fetch_head")
        || untrusted_env
            .iter()
            .any(|var| lower.contains(&format!("${var}")) || lower.contains(&format!("${{{var}")))
}

pub(super) fn run_downloads_artifact(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("gh run download") || (lower.contains("gh api") && lower.contains("/artifacts"))
}

fn expr_inner(lower: &str) -> Option<&str> {
    lower
        .trim()
        .strip_prefix("${{")
        .and_then(|rest| rest.strip_suffix("}}"))
        .map(str::trim)
}

pub(super) fn is_untrusted_ref(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if lower.contains("pull_request.head")
        || lower.contains("github.head_ref")
        || lower.contains("refs/pull/")
        || lower.contains("workflow_run.head")
    {
        return true;
    }
    lower.contains("${{")
        && !matches!(
            expr_inner(&lower),
            Some(
                "github.base_ref"
                    | "github.event.pull_request.base.sha"
                    | "github.event.pull_request.base.ref"
                    | "github.event.repository.default_branch"
                    | "github.sha"
                    | "github.ref"
                    | "github.ref_name"
            )
        )
}

pub(super) fn is_untrusted_repository(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if lower.contains("pull_request.head") || lower.contains("workflow_run.head") {
        return true;
    }
    lower.contains("${{")
        && !matches!(
            expr_inner(&lower),
            Some(
                "github.repository"
                    | "github.event.repository.full_name"
                    | "github.event.pull_request.base.repo.full_name"
            )
        )
}
