//! Where the last command of a pipeline runs. Bash runs it in a subshell
//! by default, and in the shell after `shopt -s lastpipe`, when job
//! control is inactive and the pipeline is not in the background. lsc
//! does not follow the order of the lines: a shell that can set
//! `lastpipe` counts it as on, and a shell that can turn monitor mode on
//! without also turning it off counts it as on, which gives `Subshell`.

use brush_parser::ast::{Program, SimpleCommand, Word};

use crate::calls::{self, LastPipe};

/// The pipeline settings of a shell: whether `lastpipe` is on, whether a
/// command turns monitor mode on, and whether a command turns it off.
#[derive(Clone, Copy, Default)]
pub struct Modes {
    /// `true` if the `lastpipe` option is on.
    lastpipe: bool,
    /// `true` if a shell-scoped `set` command turns monitor mode on.
    monitor: bool,
    /// `true` if a shell-scoped `set` command turns monitor mode off.
    monitor_off: bool,
}

impl Modes {
    /// Returns the settings where the last command of a pipeline runs in
    /// the shell: `lastpipe` on and monitor mode off.
    pub const fn shell() -> Self {
        Self {
            lastpipe: true,
            monitor: false,
            monitor_off: false,
        }
    }

    /// Returns where the last command of a pipeline runs in this shell.
    /// Monitor mode is off when no command turns it on, or when a command
    /// turns it off.
    pub const fn placement(self) -> LastPipe {
        if self.lastpipe && (!self.monitor || self.monitor_off) {
            LastPipe::Shell
        } else {
            LastPipe::Subshell
        }
    }

    /// Returns the settings that a subshell starts from: it copies
    /// `lastpipe`, and monitor mode starts off, because bash turns job
    /// control off in a subshell.
    pub const fn subshell(self) -> Self {
        Self {
            lastpipe: self.lastpipe,
            monitor: false,
            monitor_off: false,
        }
    }

    /// Adds the settings of another shell that runs in the same shell,
    /// such as a module that a file imports.
    pub const fn include(&mut self, other: Self) {
        self.lastpipe |= other.lastpipe;
        self.monitor |= other.monitor;
        self.monitor_off |= other.monitor_off;
    }

    /// Returns the settings of the shell of a program, starting from
    /// `inherited` and adding the effects of its shell-scoped commands.
    pub fn of(program: &Program, inherited: Self) -> Self {
        let mut modes = inherited;
        modes.apply(&shell_commands(program));
        modes
    }

    /// Returns the settings that shell-scoped `commands` give to a shell
    /// that starts from `inherited`.
    pub fn of_commands(commands: &[&SimpleCommand], inherited: Self) -> Self {
        let mut modes = inherited;
        modes.apply(commands);
        modes
    }

    /// Adds the effects of shell-scoped commands.
    fn apply(&mut self, commands: &[&SimpleCommand]) {
        self.lastpipe |= commands.iter().copied().any(shopt_changes_lastpipe);
        for &command in commands {
            if let Some(monitor) = set_monitor(command) {
                self.monitor |= monitor;
                self.monitor_off |= !monitor;
            }
        }
    }
}

/// Returns the commands of a program that run in its shell, without the
/// commands of its subshells or of its pipelines.
fn shell_commands(program: &Program) -> Vec<&SimpleCommand> {
    calls::walk_scoped(program, LastPipe::Subshell).commands
}

/// Returns the texts of the arguments of a command, without quotes.
fn argument_texts<'word>(arguments: impl Iterator<Item = &'word Word>) -> Vec<String> {
    arguments
        .map(|word| brush_parser::unquote_str(&word.value))
        .collect()
}

/// Returns `true` if a command is a `shopt` that can change `lastpipe`.
/// A query, such as `shopt -q lastpipe` or `shopt lastpipe`, sets
/// nothing; a `shopt` of a subshell sets only the subshell.
fn shopt_changes_lastpipe(command: &SimpleCommand) -> bool {
    let Some((name, arguments)) = crate::words::invocation(command) else {
        return false;
    };
    if brush_parser::unquote_str(&name.value) != "shopt" {
        return false;
    }
    shopt_arguments_change_lastpipe(&argument_texts(arguments))
}

/// Returns `true` if the arguments of `shopt` can change `lastpipe`. Only
/// a `-s` or a `-u` flag changes an option, so a query such as `shopt -q
/// lastpipe` and `shopt -p lastpipe` leaves it as it is. A word that an
/// expansion builds can be a flag or the name of the option.
fn shopt_arguments_change_lastpipe(arguments: &[String]) -> bool {
    let mut changes = false;
    let mut lastpipe = false;
    let mut options = true;
    for text in arguments {
        let dynamic = text.contains(['$', '`']);
        let flag = options && (text.starts_with('-') || text.starts_with('+')) && text.len() > 1;
        if options && text == "--" {
            options = false;
        } else if flag {
            changes |= dynamic || text.contains(['s', 'u']);
        } else {
            changes |= options && dynamic;
            lastpipe |= dynamic || text == "lastpipe";
            options = false;
        }
    }
    changes && lastpipe
}

/// Returns the monitor mode that a command sets: `Some(true)` for `set
/// -m` or `set -o monitor`, `Some(false)` for `set +m` or `set +o
/// monitor`, and `None` for any other command.
fn set_monitor(command: &SimpleCommand) -> Option<bool> {
    let (name, arguments) = crate::words::invocation(command)?;
    if brush_parser::unquote_str(&name.value) != "set" {
        return None;
    }
    set_arguments_monitor(&argument_texts(arguments))
}

/// Returns the monitor mode that the arguments of `set` set, if any. The
/// last mode in the command wins, as bash applies the options in order.
fn set_arguments_monitor(arguments: &[String]) -> Option<bool> {
    let mut monitor = None;
    let mut rest = arguments;
    while let Some((text, tail)) = rest.split_first() {
        let Some(sign) = text.chars().next().filter(|sign| matches!(sign, '-' | '+')) else {
            break;
        };
        if matches!(text.as_str(), "-" | "+" | "--") {
            break;
        }
        let flags = text.strip_prefix(sign).unwrap_or_default();
        let (mode, next_name) = flags_monitor(sign, flags);
        if mode.is_some() {
            monitor = mode;
        }
        rest = if next_name {
            set_option_name(sign, tail, &mut monitor)
        } else {
            tail
        };
    }
    monitor
}

/// Returns the words that follow the name of an option of `set`, such as
/// the word `monitor` after `-o`, and sets the monitor mode if that name
/// is `monitor`. A word that starts with `-` or `+` is a flag word, not
/// an option name, so it stays for the caller to read as flags.
fn set_option_name<'word>(
    sign: char,
    tail: &'word [String],
    monitor: &mut Option<bool>,
) -> &'word [String] {
    let Some((name, rest)) = tail.split_first() else {
        return tail;
    };
    if matches!(name.chars().next(), Some('-' | '+')) {
        return tail;
    }
    if name == "monitor" {
        *monitor = Some(sign == '-');
    }
    rest
}

/// Returns the monitor mode that the flags of a `set` option set, if they
/// name it, and whether the flags end with `-o` or `+o`, which takes the
/// next word as the name of an option. Bash reads every character of a
/// bundle as a flag, so `-om` sets monitor mode and `-oo monitor` names
/// the option after the second `o`.
fn flags_monitor(sign: char, flags: &str) -> (Option<bool>, bool) {
    let mut monitor = None;
    let mut rest = flags;
    while let Some(flag) = rest.chars().next() {
        rest = rest.strip_prefix(flag).unwrap_or_default();
        match flag {
            'm' => monitor = Some(sign == '-'),
            'o' if rest.is_empty() => return (monitor, true),
            _ => {}
        }
    }
    (monitor, false)
}
