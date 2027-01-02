//! Values that leave lucash as JSON text: `${name@J}`.

use brush_core::ShellValue;

use crate::{json, tags, value::Value};

/// Returns the JSON text of a bash value with its type tag, or of its
/// element at a literal index or key.
///
/// A variable that does not exist, and an element that the value does not
/// have, give `null`. A variable without a value whose type does not take
/// `null`, such as after `declare name: string`, has no lucash value, and
/// gives `None`.
pub fn json_text(
    tag: Option<&str>,
    shell_value: Option<&ShellValue>,
    index: Option<&str>,
) -> Option<String> {
    let read = shell_value.and_then(|found| tags::read(tag, found));
    if read.is_none() && matches!(shell_value, Some(ShellValue::Unset(_))) {
        return None;
    }
    let value = read.unwrap_or(Value::Null);
    let value = match index {
        Some(index) => element(value, index),
        None => value,
    };
    Some(json::text(&value))
}

fn element(value: Value, index: &str) -> Value {
    match value {
        Value::Array(elements) => index
            .parse::<usize>()
            .ok()
            .and_then(|at| elements.into_iter().nth(at))
            .unwrap_or(Value::Null),
        Value::Record(entries) => entries
            .into_iter()
            .find(|(key, _entry)| key == index)
            .map_or(Value::Null, |(_key, entry)| entry),
        scalar @ (Value::Text(_) | Value::Number(_) | Value::Boolean(_)) if index == "0" => scalar,
        Value::Text(_) | Value::Number(_) | Value::Boolean(_) | Value::Null => Value::Null,
    }
}
