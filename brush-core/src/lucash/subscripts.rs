//! Keys of associative arrays in arithmetic, such as `red` in `(( t[red] ))`.
//! The parser reads each key as a name that holds its bytes.

mod brackets;
mod encode;
mod expand;
mod key;
mod plain;
mod split;
mod text;

pub use encode::encode_keys;
pub(crate) use encode::{can_hold_key, encode_expanded};
pub(crate) use expand::expand;
pub(crate) use key::decode;
pub(crate) use plain::plain_text;
