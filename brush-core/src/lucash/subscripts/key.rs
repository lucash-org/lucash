//! The name that holds the bytes of a key.

use std::fmt::Write;

use super::names::is_associative;
use crate::{Shell, extensions::ShellExtensions};
use brush_parser::ast::{ArithmeticExpr, ArithmeticTarget};

pub(super) const PREFIX: &str = "__lucash_key_";

/// Returns the name for a key. An empty key stays, so the parser refuses it.
pub(super) fn encode(key: &str) -> String {
    if key.is_empty() {
        return String::new();
    }
    key.bytes().fold(PREFIX.to_owned(), |mut name, byte| {
        let _ = write!(name, "{byte:02x}");
        name
    })
}

/// Returns the key that a name holds, if `encode` gives this name.
pub(super) fn decode_name(name: &str) -> Option<String> {
    let pairs = name.strip_prefix(PREFIX)?.as_bytes().chunks(2);
    let bytes = pairs.map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok());
    let key = String::from_utf8(bytes.collect::<Option<Vec<u8>>>()?).ok()?;
    (encode(&key) == name).then_some(key)
}

/// Returns the key that a subscript of an associative array holds.
pub(crate) fn decode(
    shell: &Shell<impl ShellExtensions>,
    array: &str,
    subscript: &ArithmeticExpr,
) -> Option<String> {
    let ArithmeticExpr::Reference(ArithmeticTarget::Variable(name)) = subscript else {
        return None;
    };
    is_associative(shell, array).then(|| decode_name(name))?
}
