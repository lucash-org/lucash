//! The command line of `lsc`.

use crate::Level;

/// The usage line of `lsc`.
pub const USAGE: &str = "usage: lsc [--verify] [--level LEVEL] [--strict] [--strong] [--] FILE...\n       lsc --audit [--] FILE...\n       lsc --ci [--verify] [--level LEVEL] [--] FILE...\n       lsc --dialect [--] FILE\n       lsc --extract-yaml [--] FILE\n       lsc --target bash [--erase-types] [--verify] [--level LEVEL] [--strict] [--strong] [--] FILE";

/// What one run of `lsc` checks.
pub struct Options {
    pub check: Check,
    /// Explicitly omit runtime type and contract checks when compiling.
    pub runtime_checks: lucash_syntax::portable::RuntimeChecks,
    /// The files to check.
    pub paths: Vec<String>,
}

pub enum Check {
    Types(Level),
    Verify(Level),
    Audit,
    Ci(Level, bool),
    Dialect,
    ExtractYaml,
}

/// What the command line of `lsc` asks it to do.
pub enum Action {
    /// Check the files of the options.
    Check(Options),
    /// Type-check one file and emit standalone Bash.
    Compile(Options),
    /// Print the usage line to standard output.
    Help,
    /// Print the version line to standard output.
    Version,
}

/// Parses the arguments of `lsc` and the value of `LUCASH_LEVEL`. The
/// highest level applies. An empty `LUCASH_LEVEL` sets no level. Returns
/// what the command line asks for, or the message for standard error if
/// the command line is not valid.
pub fn parse(arguments: &[String], environment_level: Option<&str>) -> Result<Action, String> {
    let mut requested = Requested::default();
    let mut words = arguments.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--help" | "-h" => return Ok(Action::Help),
            "--version" | "-V" => return Ok(Action::Version),
            "--audit" => requested.set_mode(RequestedMode::Audit)?,
            "--ci" => requested.set_mode(RequestedMode::Ci)?,
            "--dialect" => requested.set_mode(RequestedMode::Dialect)?,
            "--extract-yaml" => requested.set_mode(RequestedMode::ExtractYaml)?,
            "--target" => requested.set_target(words.next().map(String::as_str))?,
            "--verify" => requested.verify = true,
            "--erase-types" => {
                requested.runtime_checks = lucash_syntax::portable::RuntimeChecks::Erase;
            }
            "--strict" => requested.raise_floor(Level::Strict),
            "--strong" => requested.raise_floor(Level::Strong),
            "--level" => {
                let name = words.next().ok_or_else(|| String::from(USAGE))?;
                requested.raise_floor(parse_level("--level", name)?);
            }
            "--" => {
                requested.paths.extend(words.cloned());
                break;
            }
            flag if flag.starts_with('-') && flag != "-" => {
                return Err(format!("lsc: unknown option \"{flag}\""));
            }
            _ => requested.paths.push(word.clone()),
        }
    }
    requested.action(environment_level)
}

#[derive(Default)]
struct Requested {
    floor: Option<Level>,
    mode: RequestedMode,
    verify: bool,
    runtime_checks: lucash_syntax::portable::RuntimeChecks,
    paths: Vec<String>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum RequestedMode {
    #[default]
    Normal,
    Audit,
    Ci,
    Dialect,
    ExtractYaml,
    Bash,
}

impl Requested {
    fn set_mode(&mut self, mode: RequestedMode) -> Result<(), String> {
        if self.mode != RequestedMode::Normal && self.mode != mode {
            let message = if self.mode == RequestedMode::Bash || mode == RequestedMode::Bash {
                "lsc: --target bash cannot be combined with --audit, --ci, --dialect, or --extract-yaml"
            } else {
                "lsc: --audit, --ci, --dialect, and --extract-yaml cannot be combined"
            };
            return Err(String::from(message));
        }
        self.mode = mode;
        Ok(())
    }

    fn raise_floor(&mut self, level: Level) {
        self.floor = Some(self.floor.unwrap_or(Level::Off).max(level));
    }

    fn set_target(&mut self, name: Option<&str>) -> Result<(), String> {
        if self.mode == RequestedMode::Bash {
            return Err(String::from(
                "lsc: --target cannot be specified more than once",
            ));
        }
        match name {
            Some("bash") => self.set_mode(RequestedMode::Bash),
            Some(other) => Err(format!("lsc: unknown target \"{other}\"; use bash")),
            None => Err(String::from(
                "lsc: --target requires a target name; use bash",
            )),
        }
    }

    fn action(self, environment_level: Option<&str>) -> Result<Action, String> {
        if self.runtime_checks.erased() && self.mode != RequestedMode::Bash {
            return Err(String::from("lsc: --erase-types requires --target bash"));
        }
        if self.paths.is_empty() {
            return Err(String::from(USAGE));
        }
        if self.mode == RequestedMode::Bash && self.paths.len() != 1 {
            return Err(String::from("lsc: --target bash requires exactly one file"));
        }
        let check = self.check(environment_level)?;
        let options = Options {
            check,
            runtime_checks: self.runtime_checks,
            paths: self.paths,
        };
        Ok(if self.mode == RequestedMode::Bash {
            Action::Compile(options)
        } else {
            Action::Check(options)
        })
    }

    fn check(&self, environment_level: Option<&str>) -> Result<Check, String> {
        match self.mode {
            RequestedMode::Dialect => {
                if self.verify || self.floor.is_some() || self.paths.len() != 1 {
                    return Err(String::from(
                        "lsc: --dialect requires exactly one file and no check options",
                    ));
                }
                Ok(Check::Dialect)
            }
            RequestedMode::ExtractYaml => {
                if self.verify || self.floor.is_some() || self.paths.len() != 1 {
                    return Err(String::from(
                        "lsc: --extract-yaml requires exactly one file and no check options",
                    ));
                }
                Ok(Check::ExtractYaml)
            }
            RequestedMode::Ci => {
                let floor = type_floor(environment_level, self.floor)?.max(Level::Basic);
                Ok(Check::Ci(floor, self.verify))
            }
            RequestedMode::Audit if self.verify || self.floor.is_some() => Err(
                "lsc: --audit cannot be combined with --level, --strict, --strong, or --verify"
                    .to_owned(),
            ),
            RequestedMode::Audit => Ok(Check::Audit),
            RequestedMode::Normal | RequestedMode::Bash => {
                let minimum = type_floor(environment_level, self.floor)?;
                let minimum = if self.mode == RequestedMode::Bash {
                    minimum.max(Level::Basic)
                } else {
                    minimum
                };
                if self.verify {
                    Ok(Check::Verify(minimum))
                } else {
                    Ok(Check::Types(minimum))
                }
            }
        }
    }
}

fn type_floor(environment: Option<&str>, level: Option<Level>) -> Result<Level, String> {
    let floor = level.unwrap_or(Level::Off);
    match environment.filter(|name| !name.is_empty()) {
        Some(name) => Ok(floor.max(parse_level("LUCASH_LEVEL", name)?)),
        None => Ok(floor),
    }
}

fn parse_level(source: &str, name: &str) -> Result<Level, String> {
    Level::from_name(name).ok_or_else(|| {
        format!("lsc: {source} has an unknown level \"{name}\"; use off, basic, strict, or strong")
    })
}
