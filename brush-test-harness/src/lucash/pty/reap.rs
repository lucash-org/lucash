//! The spawn and the reap of a pty shell, each while the list of `owned` is locked.

use super::Owned;
use super::end::Taken;
use crate::lucash::owned;
use expectrl::process::unix::{PtyStream, WaitStatus};
use expectrl::stream::log::LogStream;
use nix::sys::wait::{WaitPidFlag, WaitStatus as Status, waitpid};
use std::{io::Error, mem::ManuallyDrop};

impl<W: std::io::Write> Owned<LogStream<PtyStream, W>> {
    /// Spawns `cmd` on a pty and logs its output to `writer`, while the list is locked.
    pub(crate) fn spawn(cmd: std::process::Command, writer: W) -> Result<Self, expectrl::Error> {
        let mut shells = owned::lock();
        let shell = expectrl::Session::spawn(cmd)?;
        shells.push(shell.get_process().pid().as_raw());
        let shell = ManuallyDrop::new(expectrl::session::log(shell, writer)?);
        drop(shells);
        Ok(Self {
            shell,
            closed: false,
        })
    }
}

impl<S> Owned<S> {
    /// Drops the shell with the status of `taken`, and takes it off the list if it is reaped. The
    /// lock of `taken` stays held from the check, so no new shell can get the ID of this one.
    pub(super) fn close(&mut self, taken: Taken) -> std::io::Result<Option<WaitStatus>> {
        let (status, mut shells) = taken;
        let pid = self.shell.get_process().pid().as_raw();
        let process = self.shell.get_process_mut();
        let status = match status {
            Ok(WaitStatus::StillAlive) => process.exit(true).map(|_| None).map_err(Error::from),
            other => other.map(Some),
        };
        self.closed = true;
        // SAFETY: `closed` keeps this the one drop of the shell, and nothing uses it after.
        unsafe { ManuallyDrop::drop(&mut self.shell) };
        let pid = nix::unistd::Pid::from_raw(pid);
        if !matches!(
            waitpid(pid, Some(WaitPidFlag::WNOHANG)),
            Ok(Status::StillAlive)
        ) {
            shells.retain(|&listed| listed != pid.as_raw());
        }
        status
    }
}
