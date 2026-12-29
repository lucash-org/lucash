//! How a run that `output` started ended.

use std::process::{ExitStatus, Output};

/// The output of a run, and whether it reached its limit, which fails the test case.
pub(crate) struct Finished {
    pub(crate) output: Output,
    pub(crate) timed_out: bool,
}

impl Finished {
    /// A run that ended before its limit, with all of its output.
    pub(crate) const fn in_time(status: ExitStatus, stdout: Vec<u8>, stderr: Vec<u8>) -> Self {
        let output = Output {
            status,
            stdout,
            stderr,
        };
        Self {
            output,
            timed_out: false,
        }
    }

    /// A run that reached its limit. Its output is not complete, so none is kept.
    pub(crate) const fn at_limit(status: ExitStatus) -> Self {
        let output = Output {
            status,
            stdout: Vec::new(),
            stderr: Vec::new(),
        };
        Self {
            output,
            timed_out: true,
        }
    }
}
