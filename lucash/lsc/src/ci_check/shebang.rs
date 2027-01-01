//! Static identification of lucash shebangs without running the interpreter.

use std::collections::VecDeque;

pub(super) fn lucash(shebang: &str) -> bool {
    unwrap_command(shebang)
        .and_then(|words| words.first().cloned())
        .is_some_and(|first| executable(&first) == "lucash")
}

/// Resolves common `env` and `with-contenv` wrapper prefixes to the underlying
/// command and arguments without executing anything.
pub fn unwrap_command(line: &str) -> Option<Vec<String>> {
    let tokens = shlex::split(line)?;
    let mut words = VecDeque::from(tokens);
    for _ in 0..16 {
        let first = words.pop_front()?;
        match executable(&first) {
            "env" => {
                if !env(&mut words) {
                    return None;
                }
            }
            "with-contenv" => {}
            _ => {
                words.push_front(first);
                return Some(words.into_iter().collect());
            }
        }
    }
    None
}

fn env(words: &mut VecDeque<String>) -> bool {
    let mut options = true;
    for _ in 0..64 {
        let Some(word) = words.pop_front() else {
            return false;
        };
        if options && word == "--" {
            options = false;
            continue;
        }
        if options && matches!(word.as_str(), "-u" | "--unset" | "-C" | "--chdir" | "-P") {
            if words.pop_front().is_none() {
                return false;
            }
            continue;
        }
        if options && matches!(word.as_str(), "-S" | "--split-string") {
            if !split_tail(words) {
                return false;
            }
            continue;
        }
        if options
            && let Some(payload) = word
                .strip_prefix("--split-string=")
                .or_else(|| word.strip_prefix("-S"))
        {
            if !prepend_attached(words, payload) {
                return false;
            }
            continue;
        }
        if (options && word.starts_with('-')) || word.contains('=') {
            continue;
        }
        words.push_front(word);
        return true;
    }
    false
}

fn split_tail(words: &mut VecDeque<String>) -> bool {
    if words.len() != 1
        || !words
            .front()
            .is_some_and(|text| text.contains(char::is_whitespace))
    {
        return true;
    }
    words
        .pop_front()
        .is_some_and(|payload| prepend(words, &payload))
}

fn prepend_attached(words: &mut VecDeque<String>, payload: &str) -> bool {
    if !words.is_empty()
        && payload.split_once('=').is_some_and(|(key, _)| {
            !key.is_empty() && !key.starts_with('-') && !key.contains(char::is_whitespace)
        })
    {
        words.push_front(payload.to_owned());
        return true;
    }
    prepend(words, payload)
}

fn prepend(words: &mut VecDeque<String>, payload: &str) -> bool {
    let Some(tokens) = shlex::split(payload) else {
        return false;
    };
    for token in tokens.into_iter().rev() {
        words.push_front(token);
    }
    true
}

fn executable(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}
