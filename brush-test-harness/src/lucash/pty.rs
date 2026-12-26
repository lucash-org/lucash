//! The pty run of a shell. Its spawn, its reap, and the drop of its `PtyProcess`, which signals
//! and reaps a shell that still runs, all hold the lock of `owned`.

use expectrl::process::unix::WaitStatus;
mod end;
mod reap;
#[cfg(test)]
mod tests;

use std::mem::ManuallyDrop;
use std::ops::{Deref, DerefMut};

pub(super) type Shell<S> = expectrl::Session<expectrl::process::unix::UnixProcess, S>;

/// A pty session whose shell is on the list of `owned` until `finish` or the drop reaps it.
pub(crate) struct Owned<S> {
    pub(super) shell: ManuallyDrop<Shell<S>>,
    pub(super) closed: bool,
}

impl<S> Owned<S> {
    /// Reaps the shell with the status that it ends with. A shell that still runs `EXIT_LIMIT`
    /// after the call gets the signals of `PtyProcess::exit`, and then has no status (`None`).
    pub(crate) fn finish(mut self) -> std::io::Result<Option<WaitStatus>> {
        self.close(self.wait_for_end(end::EXIT_LIMIT))
    }
}

impl<S> Drop for Owned<S> {
    fn drop(&mut self) {
        if !self.closed {
            let _ = self.close(self.wait_for_end(std::time::Duration::ZERO));
        }
    }
}

impl<S> Deref for Owned<S> {
    type Target = Shell<S>;
    fn deref(&self) -> &Shell<S> {
        &self.shell
    }
}

impl<S> DerefMut for Owned<S> {
    fn deref_mut(&mut self) -> &mut Shell<S> {
        &mut self.shell
    }
}
