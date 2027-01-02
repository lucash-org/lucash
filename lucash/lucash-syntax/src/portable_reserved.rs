//! Reserved runtime syntax checks for standalone Bash.

use crate::portable::Error;

/// Reject reserved syntax anywhere in source.
pub fn check_reserved(source: &str) -> Result<(), Error> {
    for (index, line) in source.lines().enumerate() {
        check_reserved_at(line, index + 1)?;
    }
    Ok(())
}

pub fn check_reserved_at(text: &str, line: usize) -> Result<(), Error> {
    if text.contains("__lucash_") || text.contains("@J}") || text.contains('\0') {
        return Err(Error::at(
            line,
            "reserved Lucash runtime syntax is not portable",
        ));
    }
    Ok(())
}
