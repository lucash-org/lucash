//! Where the last command of a pipeline runs. Bash runs it in a subshell
//! by default, and in the shell after `shopt -s lastpipe`, when job
//! control is inactive and the pipeline is not in the background. lsc
//! does not follow the order of the lines, so a file that can set
//! `lastpipe` gets `Shell` for its pipelines, and a file that can turn
//! monitor mode on gets `Subshell`.

use brush_parser::ast::{Program, SimpleCommand, Word};

use crate::calls::{self, LastPipe};

/// Returns where the last command of a pipeline of a program runs.
/// `inherited` is the setting of the shell around the program, such as
/// the mode that a module or a command substitution gives it.
pub fn pipeline_mode(program: &Program, inherited: LastPipe) -> LastPipe {
    let lastpipe = inherited == LastPipe::Shell || sets_lastpipe(program);
    if lastpipe && !sets_monitor(program) {
        LastPipe::Shell
    } else {
        LastPipe::Subshell
    }
}

/// Returns `true` if a command of the shell of a program can set
/// `lastpipe`: it runs `shopt` with `lastpipe`, or with an argument that
/// an expansion builds. A query, such as `shopt -q lastpipe` or `shopt
/// lastpipe`, sets nothing; a `shopt` of a subshell sets only the
/// subshell. Because lsc does not follow the order of the lines, the last
/// command of each pipeline of such a program runs in the shell. This can
/// hide an error, but it gives no false error.
pub fn sets_lastpipe(program: &Program) -> bool {
    shell_commands(program)
        .into_iter()
        .any(shopt_changes_lastpipe)
}

/// Returns `true` if a command of the shell of a program turns monitor
/// mode on and no command turns it off: some command runs `set -m` or
/// `set -o monitor`, and none runs `set +m` or `set +o monitor`. Bash
/// ignores `lastpipe` while job control is active, so the last command of
/// a pipeline then runs in a subshell.
pub fn sets_monitor(program: &Program) -> bool {
    let mut enabled = false;
    let mut disabled = false;
    for command in shell_commands(program) {
        if let Some(monitor) = set_monitor(command) {
            enabled |= monitor;
            disabled |= !monitor;
        }
    }
    enabled && !disabled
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
/// is `monitor`.
fn set_option_name<'word>(
    sign: char,
    tail: &'word [String],
    monitor: &mut Option<bool>,
) -> &'word [String] {
    let Some((name, rest)) = tail.split_first() else {
        return tail;
    };
    if name == "monitor" {
        *monitor = Some(sign == '-');
    }
    rest
}

/// Returns the monitor mode that the flags of a `set` option set, if they
/// name it, and whether the flags end with `-o` or `+o`, which takes the
/// next word as the name of an option.
fn flags_monitor(sign: char, flags: &str) -> (Option<bool>, bool) {
    let mut monitor = None;
    let mut rest = flags;
    while let Some(flag) = rest.chars().next() {
        rest = rest.strip_prefix(flag).unwrap_or_default();
        match flag {
            'm' => monitor = Some(sign == '-'),
            'o' if rest.is_empty() => return (monitor, true),
            'o' => {
                if rest == "monitor" {
                    monitor = Some(sign == '-');
                }
                return (monitor, false);
            }
            _ => {}
        }
    }
    (monitor, false)
}
