//! Keys of associative arrays in arithmetic, such as `red` in `(( t[red] ))`.
//! The parser reads each key as a name that holds its bytes.

mod brackets;
mod encode;
mod expand;
mod key;
mod names;
mod plain;
mod split;
mod text;

pub use encode::encode_keys;
pub(crate) use expand::expand;
pub(crate) use key::decode;
pub(crate) use names::can_hold_key;
pub(crate) use plain::plain_text;
