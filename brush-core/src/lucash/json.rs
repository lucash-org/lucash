//! The JSON text of a variable, for `${name@J}`.

use std::sync::OnceLock;

use crate::{
    Shell,
    extensions::ShellExtensions,
    variables::{ShellValue, ShellVariable},
};

/// Returns the JSON text of a value with its lucash type tag. With an
/// index, it returns the JSON text of that element. `None` is a variable
/// without a lucash value, such as a `string` without a value.
pub type JsonText =
    fn(tag: Option<&str>, value: Option<&ShellValue>, index: Option<&str>) -> Option<String>;

static JSON_TEXT: OnceLock<JsonText> = OnceLock::new();

/// Sets the JSON text of this process, and turns on `${name@J}` in the
/// parser. Returns `false` if one was set before.
pub fn set_json_text(json_text: JsonText) -> bool {
    brush_parser::lucash::enable_json_transform();
    JSON_TEXT.set(json_text).is_ok()
}

/// Returns the JSON text of a variable, or of its element at the index. A
/// variable without a lucash value gives `null`.
pub(crate) fn json_text(
    shell: &Shell<impl ShellExtensions>,
    variable: Option<&ShellVariable>,
    index: Option<&str>,
) -> String {
    JSON_TEXT.get().map_or_else(String::new, |_json_text| {
        lucash_json(shell, variable, index).unwrap_or_else(|| String::from("null"))
    })
}

/// Returns the JSON text of a variable, or `None` if it has no lucash value.
pub(crate) fn lucash_json(
    shell: &Shell<impl ShellExtensions>,
    variable: Option<&ShellVariable>,
    index: Option<&str>,
) -> Option<String> {
    let value = variable.map(|variable| variable.resolve_value(shell));
    let tag = variable.and_then(ShellVariable::lucash_type);
    JSON_TEXT.get()?(tag, value.as_ref(), index)
}
