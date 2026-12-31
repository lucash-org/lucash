//! The command line of `lsc`.

use crate::Level;

/// The usage line of `lsc`.
pub const USAGE: &str = "usage: lsc [--verify] [--level LEVEL] [--strict] [--strong] [--] FILE...\n       lsc --audit [--] FILE...\n       lsc --ci [--verify] [--level LEVEL] [--] FILE...\n       lsc --dialect [--] FILE";

/// What one run of `lsc` checks.
pub struct Options {
    pub check: Check,
    /// The files to check.
    pub paths: Vec<String>,
}

pub enum Check {
    Types(Level),
    Verify(Level),
    Audit,
    Ci(Level, bool),
    Dialect,
}

/// What the command line of `lsc` asks it to do.
pub enum Action {
    /// Check the files of the options.
    Check(Options),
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
            "--verify" => requested.verify = true,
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
    paths: Vec<String>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum RequestedMode {
    #[default]
    Normal,
    Audit,
    Ci,
    Dialect,
}

impl Requested {
    fn set_mode(&mut self, mode: RequestedMode) -> Result<(), String> {
        if self.mode != RequestedMode::Normal && self.mode != mode {
            return Err(String::from(
                "lsc: --audit, --ci, and --dialect cannot be combined",
            ));
        }
        self.mode = mode;
        Ok(())
    }

    fn raise_floor(&mut self, level: Level) {
        self.floor = Some(self.floor.unwrap_or(Level::Off).max(level));
    }

    fn action(self, environment_level: Option<&str>) -> Result<Action, String> {
        if self.paths.is_empty() {
            return Err(String::from(USAGE));
        }
        let check = self.check(environment_level)?;
        Ok(Action::Check(Options {
            check,
            paths: self.paths,
        }))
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
            RequestedMode::Ci => {
                let floor = type_floor(environment_level, self.floor)?.max(Level::Basic);
                Ok(Check::Ci(floor, self.verify))
            }
            RequestedMode::Audit if self.verify || self.floor.is_some() => Err(
                "lsc: --audit cannot be combined with --level, --strict, --strong, or --verify"
                    .to_owned(),
            ),
            RequestedMode::Audit => Ok(Check::Audit),
            RequestedMode::Normal => {
                let minimum = type_floor(environment_level, self.floor)?;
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
