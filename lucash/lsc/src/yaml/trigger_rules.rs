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
                .is_some_and(is_untrusted_env_value)
                .then(|| name.to_ascii_lowercase())
        })
        .collect()
}

fn is_untrusted_env_value(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if lower.contains("pull_request.head")
        || lower.contains("github.head_ref")
        || lower.contains("refs/pull/")
        || lower.contains("workflow_run.head")
        || lower.contains("github.event.inputs")
    {
        return true;
    }
    let Some(inner) = expr_inner(&lower) else {
        return false;
    };
    if inner.rsplit('.').next() == Some("token") || inner.ends_with("_token") {
        return false;
    }
    inner.starts_with("inputs.") || inner.starts_with("steps.") || inner.starts_with("needs.")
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
    if lower.contains("gh pr checkout") {
        return true;
    }
    split_shell_segments(&lower)
        .into_iter()
        .any(|segment| segment_checks_out_untrusted(segment, untrusted_env))
}

fn split_shell_segments(lower: &str) -> Vec<&str> {
    lower
        .split(['\n', ';', '|'])
        .flat_map(|part| part.split("&&"))
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect()
}

fn segment_checks_out_untrusted(segment: &str, untrusted_env: &BTreeSet<String>) -> bool {
    let tokens: Vec<&str> = segment.split_whitespace().collect();
    let Some((sub, args)) = find_git_command(&tokens) else {
        return false;
    };
    let joined_args = args.join(" ");
    if matches!(sub, "fetch" | "pull") && joined_args.contains("pull/") {
        return true;
    }
    if !matches!(sub, "checkout" | "switch" | "pull" | "clone" | "reset") {
        return false;
    }
    joined_args.contains("pull_request.head")
        || joined_args.contains("head_ref")
        || joined_args.contains("workflow_run.head")
        || joined_args.contains("fetch_head")
        || joined_args.contains("refs/pull/")
        || untrusted_env
            .iter()
            .any(|var| mentions_env_var(&joined_args, var))
}

fn find_git_command<'tok>(tokens: &'tok [&'tok str]) -> Option<(&'tok str, &'tok [&'tok str])> {
    for (idx, token) in tokens.iter().enumerate() {
        let cmd = token.trim_start_matches(['(', '!']);
        if cmd != "git" {
            continue;
        }
        if let Some((sub, rest_idx)) = git_subcommand_after(tokens, idx + 1) {
            return Some((sub, tokens.get(rest_idx..).unwrap_or_default()));
        }
    }
    None
}

fn git_subcommand_after<'tok>(tokens: &[&'tok str], mut pos: usize) -> Option<(&'tok str, usize)> {
    while let Some(&word) = tokens.get(pos) {
        if matches!(word, "-c" | "--git-dir" | "--work-tree" | "--namespace") {
            pos = pos.saturating_add(2);
            continue;
        }
        if word.starts_with('-') {
            pos = pos.saturating_add(1);
            continue;
        }
        return Some((word, pos.saturating_add(1)));
    }
    None
}

fn mentions_env_var(lower: &str, var: &str) -> bool {
    let plain = format!("${var}");
    let braced = format!("${{{var}");
    has_bounded_match(lower, &plain) || has_bounded_match(lower, &braced)
}

fn has_bounded_match(haystack: &str, needle: &str) -> bool {
    let mut rest = haystack;
    while let Some(pos) = rest.find(needle) {
        let after = rest
            .get(pos.saturating_add(needle.len())..)
            .unwrap_or_default();
        if !after
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        {
            return true;
        }
        let next_start = pos.saturating_add(1);
        let Some(tail) = rest.get(next_start..) else {
            break;
        };
        rest = tail;
    }
    false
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
