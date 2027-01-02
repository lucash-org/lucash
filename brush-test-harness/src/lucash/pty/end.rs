//! The wait for the end of a pty shell. Each check locks the list of `owned`, and the last check
//! gives its lock to the caller.

use super::Owned;
use expectrl::process::unix::WaitStatus;
use std::io::Error;
use std::sync::MutexGuard;
use std::time::{Duration, Instant};

/// The time that `finish` gives a shell to end by itself, after the shell closes its pty.
pub(super) const EXIT_LIMIT: Duration = Duration::from_secs(5);

/// A status of the shell, and the lock of the list that the check held when it took the status.
pub(super) type Taken = (Result<WaitStatus, Error>, MutexGuard<'static, Vec<i32>>);

impl<S> Owned<S> {
    /// Checks the shell until it is not alive or `limit` is over. A check reaps a shell that
    /// ended, so the caller takes it off the list before it releases the lock of `Taken`.
    pub(super) fn wait_for_end(&self, limit: Duration) -> Taken {
        let start = Instant::now();
        loop {
            let shells = crate::lucash::owned::lock();
            let status = self.shell.get_process().status().map_err(Error::from);
            if !matches!(status, Ok(WaitStatus::StillAlive)) || start.elapsed() >= limit {
                return (status, shells);
            }
            drop(shells);
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
