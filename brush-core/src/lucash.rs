//! Process-wide hooks for the lucash shell.

use std::sync::OnceLock;

mod export;
mod frames;
mod functions;
pub(crate) mod interrupts;
mod json;
mod source;
mod subscripts;
mod substitution;
mod transform;
mod type_errors;
mod types;

pub(crate) use export::exported_json;
pub(crate) use frames::report_in_frame;
pub use functions::FunctionHooks;
pub(crate) use functions::{defined_function_name, function_name};
pub(crate) use json::json_text;
pub use json::{JsonText, set_json_text};
pub(crate) use source::source_transform;
pub use source::{SourceText, SourceTransform, set_source_transform};
pub use subscripts::encode_keys;
pub(crate) use subscripts::{can_hold_key, decode, expand, plain_text};
pub use substitution::command_output;
pub(crate) use transform::{transform_reader, transform_string};
pub(crate) use type_errors::{builtin_error, located_message};
pub(crate) use types::checked_update;
pub use types::{ValueCheck, check_value, set_value_check};

static PRODUCT_NAME: OnceLock<&'static str> = OnceLock::new();

/// Sets the product name of the shell in this process.
pub fn set_product_name(name: &'static str) -> bool {
    PRODUCT_NAME.set(name).is_ok()
}

/// Returns the product name of the shell in this process.
pub fn product_name() -> &'static str {
    PRODUCT_NAME.get().copied().unwrap_or("brush")
}
