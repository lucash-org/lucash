//! Native Lucash commands with no standalone Bash implementation.

use crate::portable::Error;

/// Refuse direct calls, including command/builtin prefixes and nested shell
/// constructs. These names are the public packed arena runtime registrations;
/// do not reject unrelated commands merely because they look similar.
pub fn check(name: &str, line: usize) -> Result<(), Error> {
    if matches!(
        name,
        "packed_open"
            | "packed_append"
            | "packed_get"
            | "packed_close"
            | "packed_fold"
            | "packed_terms_open"
            | "packed_terms_reset"
            | "packed_terms_open_compact"
            | "packed_terms_reset_compact"
            | "packed_terms_append_app_batch"
            | "packed_terms_append"
            | "packed_terms_lift"
            | "packed_terms_substitute"
            | "packed_terms_row"
            | "packed_terms_close"
            | "packed_terms_count"
            | "packed_terms_refresh"
            | "packed_terms_generated"
            | "packed_terms_counts"
            | "packed_terms_external_rewrite"
            | "packed_terms_lift_deep"
            | "packed_terms_substitute_deep"
    ) {
        return Err(Error::at(
            line,
            "native packed arena command requires the Lucash runtime",
        ));
    }
    Ok(())
}
