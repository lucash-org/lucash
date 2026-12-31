//! Action, reference, environment taint, and command predicates for dangerous triggers.

use std::collections::{BTreeMap, BTreeSet};

use super::parse::Node;

pub(super) use super::trigger_commands::{run_checks_out_untrusted, run_downloads_artifact};

/// Whether an environment binding currently holds an untrusted value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EnvTaint {
    Safe,
    Untrusted,
}

/// Applies `env:` mapping entries from `node` on top of `base`, allowing safe
/// overrides at job or step scope to clear inherited taint.
pub(super) fn merge_env_taint(
    base: &BTreeMap<String, EnvTaint>,
    node: Option<&Node>,
) -> BTreeMap<String, EnvTaint> {
    let mut merged = base.clone();
    let Some(entries) = node.and_then(Node::as_map) else {
        return merged;
    };
    for (key, val) in entries {
        let Some(name) = key.as_str() else {
            continue;
        };
        let state = if val.as_str().is_some_and(is_untrusted_env_value) {
            EnvTaint::Untrusted
        } else {
            EnvTaint::Safe
        };
        merged.insert(name.to_ascii_lowercase(), state);
    }
    merged
}

/// Extracts the currently untrusted variable names from an effective `env:` map.
pub(super) fn untrusted_names(env: &BTreeMap<String, EnvTaint>) -> BTreeSet<String> {
    env.iter()
        .filter(|(_, state)| matches!(state, EnvTaint::Untrusted))
        .map(|(name, _)| name.clone())
        .collect()
}

/// Normalizes bracket-style GitHub expression property accesses such as
/// `github['head_ref']` or `github["event"]["pull_request"]` into dot notation.
pub(super) fn normalize_context_access(lower: &str) -> String {
    let chars: Vec<char> = lower.chars().collect();
    let mut out = String::with_capacity(lower.len());
    let mut idx = 0usize;
    while let Some(&ch) = chars.get(idx) {
        if ch == '['
            && let Some((key, next_idx)) = parse_bracket_key(&chars, idx + 1)
        {
            out.push('.');
            out.push_str(&key);
            idx = next_idx;
            continue;
        }
        out.push(ch);
        idx = idx.saturating_add(1);
    }
    out
}

fn parse_bracket_key(chars: &[char], mut idx: usize) -> Option<(String, usize)> {
    while chars.get(idx).is_some_and(|ch| ch.is_whitespace()) {
        idx = idx.saturating_add(1);
    }
    let quote = *chars.get(idx)?;
    if quote != '\'' && quote != '"' {
        return None;
    }
    idx = idx.saturating_add(1);
    let mut key = String::new();
    while let Some(&ch) = chars.get(idx) {
        if ch == quote {
            idx = idx.saturating_add(1);
            while chars.get(idx).is_some_and(|ws| ws.is_whitespace()) {
                idx = idx.saturating_add(1);
            }
            if chars.get(idx) == Some(&']') && !key.is_empty() {
                return Some((key, idx.saturating_add(1)));
            }
            return None;
        }
        key.push(ch);
        idx = idx.saturating_add(1);
    }
    None
}

pub(super) fn has_untrusted_context(normalized: &str) -> bool {
    normalized.contains("pull_request.head")
        || normalized.contains("github.head_ref")
        || normalized.contains("refs/pull/")
        || normalized.contains("workflow_run.head")
}

pub(super) fn is_untrusted_env_value(value: &str) -> bool {
    let normalized = normalize_context_access(&value.to_ascii_lowercase());
    if has_untrusted_context(&normalized) || normalized.contains("github.event.inputs") {
        return true;
    }
    let Some(inner) = expr_inner(&normalized) else {
        return false;
    };
    if inner.rsplit('.').next() == Some("token") || inner.ends_with("_token") {
        return false;
    }
    inner.starts_with("inputs.") || inner.starts_with("steps.") || inner.starts_with("needs.")
}

pub(super) fn expr_inner(lower: &str) -> Option<&str> {
    lower
        .trim()
        .strip_prefix("${{")
        .and_then(|rest| rest.strip_suffix("}}"))
        .map(str::trim)
}

pub(super) fn is_untrusted_ref(value: &str) -> bool {
    let norm = normalize_context_access(&value.to_ascii_lowercase());
    has_untrusted_context(&norm)
        || (norm.contains("${{")
            && !matches!(
                expr_inner(&norm),
                Some(
                    "github.base_ref"
                        | "github.event.pull_request.base.sha"
                        | "github.event.pull_request.base.ref"
                        | "github.event.repository.default_branch"
                        | "github.sha"
                        | "github.ref"
                        | "github.ref_name"
                )
            ))
}

pub(super) fn is_untrusted_repository(value: &str) -> bool {
    let norm = normalize_context_access(&value.to_ascii_lowercase());
    norm.contains("pull_request.head")
        || norm.contains("workflow_run.head")
        || (norm.contains("${{")
            && !matches!(
                expr_inner(&norm),
                Some(
                    "github.repository"
                        | "github.event.repository.full_name"
                        | "github.event.pull_request.base.repo.full_name"
                )
            ))
}
