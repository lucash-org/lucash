//! The settings of a project: the `[types]` table of the nearest
//! `lucash.toml`. `level` gives the lowest level of each file, and
//! `allow-expect-error = false` makes each `# lsc-expect-error` an error.

use std::path::{Path, PathBuf};

use crate::{Level, expect::Comments};

const FILE_NAME: &str = "lucash.toml";

/// The settings of the `[types]` table of a project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Types {
    /// The lowest level of each file of the project.
    pub level: Level,
    /// What a `# lsc-expect-error` comment can do.
    pub comments: Comments,
}

const NO_PROJECT: Types = Types {
    level: Level::Off,
    comments: Comments::Allowed,
};

/// Returns the level that the project of a script sets.
///
/// The project is the nearest `lucash.toml` in the folder of the script or
/// in a parent folder. A script outside a project, or a project without a
/// level, gets `Level::Off`. Returns the message of an error in
/// `lucash.toml`.
pub fn project_level(script: &Path) -> Result<Level, String> {
    project_types(script).map(|types| types.level)
}

/// Returns the settings of the `[types]` table of the project of a script.
/// A script outside a project gets `Level::Off`, and its comments allow
/// errors. Returns the message of an error in `lucash.toml`.
pub fn project_types(script: &Path) -> Result<Types, String> {
    let Some(config) = find(script) else {
        return Ok(NO_PROJECT);
    };
    let text = crate::read_source::regular(&config)
        .map_err(|error| problem(&config, &error.to_string()))?;
    let table = text
        .parse::<toml::Table>()
        .map_err(|error| problem(&config, error.message()))?;
    let types = table.get("types").and_then(toml::Value::as_table);
    Ok(Types {
        level: level(types, &config)?,
        comments: comments(types, &config)?,
    })
}

fn level(types: Option<&toml::Table>, config: &Path) -> Result<Level, String> {
    let Some(level) = types.and_then(|types| types.get("level")) else {
        return Ok(Level::Off);
    };
    let name = level
        .as_str()
        .ok_or_else(|| problem(config, "`level` in the [types] table must be text"))?;
    Level::from_name(name).ok_or_else(|| {
        let message = format!("unknown level \"{name}\"; use off, basic, strict, or strong");
        problem(config, &message)
    })
}

fn comments(types: Option<&toml::Table>, config: &Path) -> Result<Comments, String> {
    let Some(value) = types.and_then(|types| types.get("allow-expect-error")) else {
        return Ok(Comments::Allowed);
    };
    match value.as_bool() {
        Some(true) => Ok(Comments::Allowed),
        Some(false) => Ok(Comments::Forbidden),
        None => Err(problem(
            config,
            "`allow-expect-error` in the [types] table must be true or false",
        )),
    }
}

/// Returns the nearest `lucash.toml` in a parent folder of a script.
pub fn find(script: &Path) -> Option<PathBuf> {
    let absolute = std::path::absolute(script).ok()?;
    absolute
        .ancestors()
        .skip(1)
        .map(|folder| folder.join(FILE_NAME))
        .find(|path| path.is_file())
}

fn problem(config: &Path, message: &str) -> String {
    format!("{}: {message}", config.display())
}
