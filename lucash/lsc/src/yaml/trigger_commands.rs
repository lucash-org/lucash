//! Recognizes executable checkout and artifact commands and tracks script assignments.

use std::collections::BTreeSet;

use super::{
    trigger_nested,
    trigger_rules::{has_untrusted_context, is_untrusted_env_value, normalize_context_access},
    trigger_shell,
};

pub(super) fn run_checks_out_untrusted(text: &str, untrusted_env: &BTreeSet<String>) -> bool {
    direct_checkout(text, untrusted_env)
        || trigger_nested::any(text, |nested| direct_checkout(nested, untrusted_env))
}

fn direct_checkout(text: &str, untrusted_env: &BTreeSet<String>) -> bool {
    let segments = trigger_shell::executable_segments(text);
    let mut tracked = untrusted_env.clone();
    for segment in &segments {
        if segment_checks_out_untrusted(segment, &tracked)
            || trigger_nested::any(segment, |nested| direct_checkout(nested, &tracked))
        {
            return true;
        }
        collect_script_untrusted_vars(segment, &mut tracked);
    }
    false
}

pub(super) fn run_downloads_artifact(text: &str) -> bool {
    direct_download(text) || trigger_nested::any(text, direct_download)
}

fn direct_download(text: &str) -> bool {
    for segment in trigger_shell::executable_segments(text) {
        let tokens = trigger_shell::tokenize_words(&segment);
        let cmd = command_slice(&tokens);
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
    let cmd = command_slice(&tokens);
    let Some(first) = cmd.first().map(|word| command_word(word)) else {
        return false;
    };
    if first == "gh" {
        return cmd.get(1).map(|word| command_word(word)).as_deref() == Some("pr")
            && cmd.get(2).map(|word| command_word(word)).as_deref() == Some("checkout");
    }
    if first != "git" {
        return false;
    }
    let Some((sub, rest_idx)) = git_subcommand_after(cmd, 1) else {
        return false;
    };
    let joined_args = cmd.get(rest_idx..).unwrap_or_default().join(" ");
    let normalized = normalize_context_access(&joined_args);
    if matches!(sub.as_str(), "fetch" | "pull") && normalized.contains("pull/") {
        return true;
    }
    if !matches!(
        sub.as_str(),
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
    if cmd.first().map(|word| command_word(word)).as_deref() != Some("gh") {
        return false;
    }
    match cmd.get(1).map(|word| command_word(word)).as_deref() {
        Some("run") => cmd.get(2).map(|word| command_word(word)).as_deref() == Some("download"),
        Some("api") => cmd.iter().skip(2).any(|arg| arg.contains("/artifacts")),
        _ => false,
    }
}

fn command_slice(tokens: &[String]) -> &[String] {
    const SKIP: &[&str] = &[
        "", "if", "then", "elif", "else", "do", "while", "until", "time", "{", "command", "exec",
        "env", "sudo",
    ];
    let mut pos = 0usize;
    while let Some(word) = tokens.get(pos) {
        let bare = brush_parser::unquote_str(word.trim_start_matches(['(', '!']));
        if SKIP.contains(&bare.as_str()) || is_env_assignment(word) {
            pos = pos.saturating_add(1);
            continue;
        }
        break;
    }
    tokens.get(pos..).unwrap_or_default()
}

fn is_env_assignment(word: &str) -> bool {
    let Some((lhs, _)) = word.split_once('=') else {
        return false;
    };
    !lhs.is_empty()
        && lhs
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn command_word(word: &str) -> String {
    brush_parser::unquote_str(word.trim_start_matches(['(', '!']).trim_end_matches(')'))
}

fn git_subcommand_after(tokens: &[String], mut pos: usize) -> Option<(String, usize)> {
    while let Some(raw) = tokens.get(pos) {
        let word = command_word(raw);
        if matches!(
            word.as_str(),
            "-c" | "--git-dir" | "--work-tree" | "--namespace"
        ) {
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
