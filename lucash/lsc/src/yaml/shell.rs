//! Shell dialect resolution for GitHub Actions `shell:` and `runs-on:` fields.

use crate::ci_check::shebang;

/// Supported shell dialects for embedded YAML scripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Dialect {
    Bash,
    Sh,
    Dash,
    Busybox,
    Lucash,
}

impl Dialect {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Bash => "bash",
            Self::Sh => "sh",
            Self::Dash => "dash",
            Self::Busybox => "busybox",
            Self::Lucash => "lucash",
        }
    }
}

/// Whether the runner enables `-e` (`errexit`) by default for this step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Errexit {
    DefaultOn,
    Custom,
}

/// Result of resolving an explicit `shell:` value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Resolution {
    Supported(Dialect, Errexit),
    Unsupported(String),
    Invalid(String),
}

/// Whether a workflow job runs directly on a host runner or inside a container.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum JobHost {
    Runner,
    Container,
}

/// Result of inferring the default shell from a job's `runs-on:` and `container:`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ImplicitShell {
    Bash,
    Sh,
    WindowsPwsh,
    AmbiguousBash,
}

/// Whether a step belongs to a workflow job or a composite action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StepKind {
    Workflow,
    Composite,
}

/// Step `if:` guard and runner matrix expression used to detect Windows-only steps.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct StepGuard<'ctx> {
    pub(super) step_if: Option<&'ctx str>,
    pub(super) runner_matrix: Option<&'ctx str>,
}

/// Outcome of resolving a step's shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum StepShell {
    Supported(Dialect, Errexit, Option<String>),
    Skip(String),
    Error(String),
}

/// Classifies an explicit GitHub Actions `shell:` specifier.
pub(super) fn resolve(spec: &str) -> Resolution {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Resolution::Invalid("empty shell specifier".to_owned());
    }
    match trimmed {
        "bash" => return Resolution::Supported(Dialect::Bash, Errexit::DefaultOn),
        "sh" => return Resolution::Supported(Dialect::Sh, Errexit::DefaultOn),
        "pwsh" | "powershell" | "cmd" | "python" => {
            return Resolution::Unsupported(trimmed.to_owned());
        }
        _ => {}
    }
    resolve_custom(trimmed)
}

fn resolve_custom(spec: &str) -> Resolution {
    if spec.contains("${{") {
        return Resolution::Unsupported(spec.to_owned());
    }
    let Some(words) = unwrap_shell_words(spec) else {
        return Resolution::Invalid(format!("cannot parse shell template `{spec}`"));
    };
    let Some(first) = words.first() else {
        return Resolution::Invalid(format!("cannot identify interpreter in `{spec}`"));
    };
    let raw_name = first.rsplit(['/', '\\']).next().unwrap_or(first.as_str());
    let lower = raw_name.to_ascii_lowercase();
    let name = lower.strip_suffix(".exe").unwrap_or(lower.as_str());
    let errexit = if has_errexit_flag(&words) {
        Errexit::DefaultOn
    } else {
        Errexit::Custom
    };
    match name {
        "bash" => Resolution::Supported(Dialect::Bash, errexit),
        "sh" => Resolution::Supported(Dialect::Sh, errexit),
        "dash" | "ash" => Resolution::Supported(Dialect::Dash, errexit),
        "lucash" => Resolution::Supported(Dialect::Lucash, errexit),
        "busybox" => match words.get(1).map(String::as_str) {
            Some("sh" | "ash") => Resolution::Supported(Dialect::Busybox, errexit),
            _ => Resolution::Unsupported(spec.to_owned()),
        },
        _ => Resolution::Unsupported(raw_name.to_owned()),
    }
}

fn unwrap_shell_words(spec: &str) -> Option<Vec<String>> {
    let mut words = shebang::unwrap_command(spec)?;
    for _ in 0..8 {
        let stripped = strip_command_wrappers(&words).to_vec();
        if stripped.len() == words.len() {
            break;
        }
        let joined = stripped
            .iter()
            .map(|word| {
                shlex::try_quote(word).map_or_else(|_| word.clone(), std::borrow::Cow::into_owned)
            })
            .collect::<Vec<_>>()
            .join(" ");
        words = shebang::unwrap_command(&joined).unwrap_or(stripped);
    }
    Some(words)
}

fn strip_command_wrappers(words: &[String]) -> &[String] {
    let mut slice = words;
    for _ in 0..8 {
        let Some(first) = slice.first() else {
            break;
        };
        let name = first.rsplit(['/', '\\']).next().unwrap_or(first.as_str());
        slice = match name {
            "sudo" => skip_sudo_flags(slice.get(1..).unwrap_or_default()),
            "nice" => skip_nice_flags(slice.get(1..).unwrap_or_default()),
            _ => break,
        };
    }
    slice
}

const SUDO_VALUE_FLAGS: &[&str] = &[
    "-u",
    "--user",
    "-g",
    "--group",
    "-C",
    "-D",
    "--chdir",
    "-R",
    "--chroot",
    "-h",
    "--host",
    "-p",
    "--prompt",
    "-r",
    "--role",
    "-t",
    "--type",
    "-T",
    "--command-timeout",
];

fn sudo_takes_value(word: &str) -> bool {
    if SUDO_VALUE_FLAGS.contains(&word) {
        return true;
    }
    let Some(short) = word.strip_prefix('-') else {
        return false;
    };
    !short.starts_with('-')
        && short.len() > 1
        && short.chars().all(|ch| ch.is_ascii_alphabetic())
        && short.chars().last().is_some_and(|ch| {
            matches!(
                ch,
                'u' | 'g' | 'C' | 'D' | 'R' | 'h' | 'p' | 'r' | 't' | 'T'
            )
        })
}

fn skip_sudo_flags(mut words: &[String]) -> &[String] {
    while let Some(word) = words.first() {
        if word == "--" {
            return words.get(1..).unwrap_or_default();
        }
        if sudo_takes_value(word) {
            words = words.get(2..).unwrap_or_default();
            continue;
        }
        if word.starts_with('-') || word.contains('=') {
            words = words.get(1..).unwrap_or_default();
            continue;
        }
        break;
    }
    words
}

fn skip_nice_flags(mut words: &[String]) -> &[String] {
    while let Some(word) = words.first() {
        if word == "--" {
            return words.get(1..).unwrap_or_default();
        }
        if matches!(word.as_str(), "-n" | "--adjustment") {
            words = words.get(2..).unwrap_or_default();
            continue;
        }
        if word.starts_with('-') {
            words = words.get(1..).unwrap_or_default();
            continue;
        }
        break;
    }
    words
}

fn has_errexit_flag(words: &[String]) -> bool {
    let short_e = words.iter().skip(1).any(|arg| {
        arg == "-e"
            || (arg.starts_with('-')
                && !arg.starts_with("--")
                && arg.chars().skip(1).all(|ch| ch.is_ascii_alphabetic())
                && arg.contains('e'))
    });
    let opt_errexit = words.windows(2).any(|pair| {
        pair.first().map(String::as_str) == Some("-o")
            && pair.get(1).map(String::as_str) == Some("errexit")
    });
    short_e || opt_errexit
}

/// Resolves the shell for one workflow or composite action `run:` step.
pub(super) fn resolve_step(
    explicit: Option<&str>,
    implicit: ImplicitShell,
    composite: StepKind,
    guard: StepGuard<'_>,
) -> StepShell {
    if let Some(spec) = explicit {
        return match resolve(spec) {
            Resolution::Supported(dialect, errexit) => StepShell::Supported(dialect, errexit, None),
            Resolution::Unsupported(name) => {
                StepShell::Skip(format!("skipping run step with unsupported shell `{name}`"))
            }
            Resolution::Invalid(reason) => StepShell::Error(reason),
        };
    }
    if matches!(composite, StepKind::Composite) {
        return StepShell::Error("composite action `run` step is missing required `shell`".into());
    }
    if matches!(implicit, ImplicitShell::AmbiguousBash)
        && super::classify::is_windows_only_condition(guard.step_if, guard.runner_matrix)
    {
        return StepShell::Skip("skipping Windows-only run step with default shell `pwsh`".into());
    }
    match implicit {
        ImplicitShell::Bash => StepShell::Supported(Dialect::Bash, Errexit::DefaultOn, None),
        ImplicitShell::Sh => StepShell::Supported(Dialect::Sh, Errexit::DefaultOn, None),
        ImplicitShell::WindowsPwsh => {
            StepShell::Skip("skipping run step with default Windows shell `pwsh`".into())
        }
        ImplicitShell::AmbiguousBash => StepShell::Supported(
            Dialect::Bash,
            Errexit::DefaultOn,
            Some("implicit shell for dynamic `runs-on`; auditing as `bash`".into()),
        ),
    }
}
