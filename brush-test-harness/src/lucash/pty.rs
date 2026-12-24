//! The pty run of a shell. Its spawn, its reap, and the drop of its `PtyProcess`, which signals
//! and reaps a shell that still runs, all hold the lock of `owned`.

use expectrl::process::unix::WaitStatus;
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
    /// Reaps the shell while the list is locked. A shell that still runs gets the signals of
    /// `PtyProcess::exit`, the last of them SIGKILL, and then has no status (`None`).
    pub(crate) fn finish(mut self) -> std::io::Result<Option<WaitStatus>> {
        let mut shells = crate::lucash::owned::lock();
        let status = self.close(&mut shells);
        drop(shells);
        status
    }
}

impl<S> Drop for Owned<S> {
    fn drop(&mut self) {
        if !self.closed {
            let _ = self.close(&mut crate::lucash::owned::lock());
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
