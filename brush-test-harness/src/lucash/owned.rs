//! The shells that the harness started and did not reap yet. Each spawn and each reap of a shell
//! holds the lock of the list, so the kernel gives the ID of a listed shell to no other process.

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use std::process::{Child, ExitStatus};
use std::sync::{Mutex, MutexGuard, PoisonError};

static SHELLS: Mutex<Vec<i32>> = Mutex::new(Vec::new());

/// Locks the list of the shells that are not reaped.
pub(crate) fn lock() -> MutexGuard<'static, Vec<i32>> {
    SHELLS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Gives the ID of a child as the list keeps it.
pub(crate) fn id(pid: u32) -> i32 {
    i32::try_from(pid).unwrap_or(i32::MAX)
}

/// Spawns `cmd` while the list is locked, and lists the child.
pub(crate) fn spawn(cmd: &mut std::process::Command) -> std::io::Result<Child> {
    let mut shells = lock();
    let child = cmd.spawn()?;
    shells.push(id(child.id()));
    drop(shells);
    Ok(child)
}

/// Reaps `child` if it exited, while the list is locked, and takes it off the list.
pub(crate) fn try_reap(child: &mut Child) -> std::io::Result<Option<ExitStatus>> {
    let mut shells = lock();
    let status = child.try_wait()?;
    if status.is_some() {
        shells.retain(|&shell| shell != id(child.id()));
    }
    drop(shells);
    Ok(status)
}

/// Kills the group and the process of each listed shell, then exits while `shells` stays locked,
/// so that no other thread starts or reaps a shell meanwhile.
pub(super) fn end_shells(shells: MutexGuard<'static, Vec<i32>>) -> ! {
    for &shell in shells.iter() {
        let _ = kill(Pid::from_raw(-shell), Signal::SIGKILL);
        let _ = kill(Pid::from_raw(shell), Signal::SIGKILL);
    }
    std::mem::forget(shells);
    std::process::exit(128 + 15)
}
