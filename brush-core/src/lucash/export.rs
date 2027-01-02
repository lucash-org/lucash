//! The environment text of an exported lucash array or record.

use super::json::lucash_json;
use crate::{
    Shell,
    extensions::ShellExtensions,
    variables::{ShellValue, ShellVariable},
};

/// Returns the JSON text that a child process gets for an exported array,
/// record, or `null` with a lucash type tag. Bash exports no array, so an
/// array without a tag keeps that rule. A variable without a value whose
/// type does not take `null` has no lucash value, so it gets no value, as
/// in bash.
pub(crate) fn exported_json(
    shell: &Shell<impl ShellExtensions>,
    variable: &ShellVariable,
) -> Option<String> {
    variable.lucash_type()?;
    let array = matches!(
        variable.value(),
        ShellValue::IndexedArray(_) | ShellValue::AssociativeArray(_) | ShellValue::Unset(_)
    );
    array.then(|| lucash_json(shell, Some(variable), None))?
}
