//! The pipes and the process group of a shell that `output` runs.

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use std::io::{Read, Result};
use std::process::{Child, ExitStatus};
use std::sync::mpsc::{Receiver, channel};

/// Kills the group of `child`, which is not reaped, so the group is its own; then reaps it and
/// takes it off the list of `owned`, while the list is locked.
pub(super) fn end_group(child: &mut Child) -> Result<ExitStatus> {
    let mut shells = super::owned::lock();
    let shell = super::owned::id(child.id());
    let _ = kill(Pid::from_raw(-shell), Signal::SIGKILL);
    let status = child.wait()?;
    shells.retain(|&listed| listed != shell);
    drop(shells);
    Ok(status)
}

/// Reads all of `pipe` on a thread of its own, and sends the result when the pipe closes.
pub(super) fn read(pipe: Option<impl Read + Send + 'static>) -> Receiver<Result<Vec<u8>>> {
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = pipe.map_or(Ok(0), |mut pipe| pipe.read_to_end(&mut bytes));
        let _ = sender.send(result.map(|_| bytes));
    });
    receiver
}
