//! Keys of associative arrays in arithmetic.

mod brackets;
mod encode;
mod expand;
mod key;
mod names;
mod plain;
mod split;
mod text;

pub use encode::encode_keys;
pub(crate) use expand::{expand, expand_with_keys_nonfatal};
pub(crate) use key::decode;
pub(crate) use names::can_hold_key;
pub(crate) use plain::plain_text;
