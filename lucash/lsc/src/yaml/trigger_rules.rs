//! Action, reference, environment taint, and command predicates for dangerous triggers.

use std::collections::{BTreeMap, BTreeSet};

use super::{parse::Node, trigger_shell};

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

fn has_untrusted_context(normalized: &str) -> bool {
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

pub(super) fn run_checks_out_untrusted(text: &str, untrusted_env: &BTreeSet<String>) -> bool {
    let segments = trigger_shell::executable_segments(text);
    let mut tracked = untrusted_env.clone();
    for segment in &segments {
        if segment_checks_out_untrusted(segment, &tracked) {
            return true;
        }
        collect_script_untrusted_vars(segment, &mut tracked);
    }
    false
}

pub(super) fn run_downloads_artifact(text: &str) -> bool {
    for segment in trigger_shell::executable_segments(text) {
        let tokens = trigger_shell::tokenize_words(&segment);
        let cmd = trigger_shell::command_slice(&tokens);
        if is_gh_artifact_download(cmd) {
            return true;
        }
    }
    false
}

fn collect_script_untrusted_vars(segment: &str, tracked: &mut BTreeSet<String>) {
    const PREFIXES: &[&str] = &["then ", "else ", "do ", "export ", "local ", "readonly "];
    let mut body = segment.trim_start();
    for _ in 0..4 {
        let Some(rest) = PREFIXES.iter().find_map(|prefix| body.strip_prefix(prefix)) else {
            break;
        };
        body = rest.trim_start();
    }
    let Some((lhs, raw_rhs)) = body.split_once('=') else {
        return;
    };
    let rhs = strip_matching_quotes(raw_rhs.trim());
    let valid = !lhs.is_empty()
        && lhs
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
    if valid
        && (is_untrusted_env_value(rhs) || tracked.iter().any(|var| mentions_env_var(rhs, var)))
    {
        tracked.insert(lhs.to_owned());
    }
}

fn strip_matching_quotes(text: &str) -> &str {
    text.strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .or_else(|| {
            text.strip_prefix('\'')
                .and_then(|rest| rest.strip_suffix('\''))
        })
        .unwrap_or(text)
}

fn segment_checks_out_untrusted(segment: &str, untrusted_env: &BTreeSet<String>) -> bool {
    let tokens = trigger_shell::tokenize_words(segment);
    let cmd = trigger_shell::command_slice(&tokens);
    let Some(first) = cmd.first().map(|word| word.trim_start_matches(['(', '!'])) else {
        return false;
    };
    if first == "gh" {
        return cmd.get(1).map(String::as_str) == Some("pr")
            && cmd.get(2).map(String::as_str) == Some("checkout");
    }
    if first != "git" {
        return false;
    }
    let Some((sub, rest_idx)) = git_subcommand_after(cmd, 1) else {
        return false;
    };
    let joined_args = cmd.get(rest_idx..).unwrap_or_default().join(" ");
    let normalized = normalize_context_access(&joined_args);
    if matches!(sub, "fetch" | "pull") && normalized.contains("pull/") {
        return true;
    }
    if !matches!(
        sub,
        "checkout" | "switch" | "pull" | "fetch" | "clone" | "reset"
    ) {
        return false;
    }
    has_untrusted_context(&normalized)
        || normalized.contains("head_ref")
        || normalized.contains("fetch_head")
        || untrusted_env
            .iter()
            .any(|var| mentions_env_var(&joined_args, var))
}

fn is_gh_artifact_download(cmd: &[String]) -> bool {
    if cmd.first().map(|word| word.trim_start_matches(['(', '!'])) != Some("gh") {
        return false;
    }
    match cmd.get(1).map(String::as_str) {
        Some("run") => cmd.get(2).map(String::as_str) == Some("download"),
        Some("api") => cmd.iter().skip(2).any(|arg| arg.contains("/artifacts")),
        _ => false,
    }
}

fn git_subcommand_after(tokens: &[String], mut pos: usize) -> Option<(&str, usize)> {
    while let Some(word) = tokens.get(pos).map(String::as_str) {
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
        let Some(tail) = rest.get(pos.saturating_add(1)..) else {
            break;
        };
        rest = tail;
    }
    false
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
