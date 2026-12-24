//! On SIGTERM, the harness kills the group of each listed shell and exits, so that a time limit
//! around the harness also ends its shells, which run in sessions of their own.

use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, Signal, sigaction};
use std::os::fd::{IntoRawFd, OwnedFd};
use std::sync::atomic::{AtomicI32, Ordering};

static WAKE: AtomicI32 = AtomicI32::new(-1);

extern "C" fn on_term(_: nix::libc::c_int) {
    let byte = 1_u8;
    // SAFETY: write is async-signal-safe, and it reads one byte from the stack.
    let _ = unsafe { nix::libc::write(WAKE.load(Ordering::Relaxed), (&raw const byte).cast(), 1) };
}

/// Gives SIGCHLD its default action, so that only a wait reaps a child, and makes SIGTERM end
/// each listed shell. The runner calls it once, before it starts a shell.
pub(crate) fn install() -> std::io::Result<()> {
    let (read, write) = nix::unistd::pipe()?;
    for fd in [&read, &write] {
        nix::fcntl::fcntl(
            fd,
            nix::fcntl::FcntlArg::F_SETFD(nix::fcntl::FdFlag::FD_CLOEXEC),
        )?;
    }
    WAKE.store(write.into_raw_fd(), Ordering::SeqCst);
    std::thread::spawn(move || end_shells_on_term(&read));
    let action = |handler| SigAction::new(handler, SaFlags::SA_RESTART, SigSet::empty());
    // SAFETY: the handlers are the default action and a function that only calls write.
    unsafe { sigaction(Signal::SIGCHLD, &action(SigHandler::SigDfl))? };
    // SAFETY: as above.
    unsafe { sigaction(Signal::SIGTERM, &action(SigHandler::Handler(on_term))) }?;
    Ok(())
}

fn end_shells_on_term(wake: &OwnedFd) {
    let mut byte = [0_u8; 1];
    loop {
        match nix::unistd::read(wake, &mut byte) {
            Ok(1) => super::owned::end_shells(super::owned::lock()),
            Err(nix::errno::Errno::EINTR) => {}
            _ => return,
        }
    }
}
