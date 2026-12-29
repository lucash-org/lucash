//! Tests of the pty list. Each shell ends by itself. Only a `finish` that does not wait for the
//! end of its shell sends a signal, and then only to the shell of its own test.

use crate::lucash::owned;
use crate::lucash::owned_tests::within_5_seconds;
use std::process::Command;

#[test]
fn a_pty_shell_is_listed_until_finish_reaps_it() {
    use expectrl::{Expect, process::unix::WaitStatus};
    let (mut log, cmd) = (Vec::new(), Command::new("true"));
    let owned = super::Owned::spawn(cmd, std::io::Cursor::new(&mut log)).unwrap();
    let mut shell = std::mem::ManuallyDrop::new(owned);
    let pid = shell.get_process().pid().as_raw();
    assert!(owned::lock().contains(&pid) && shell.expect(expectrl::Eof).is_ok());
    let stat = || {
        Command::new("ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output()
    };
    assert!(within_5_seconds(
        || stat().is_ok_and(|out| out.stdout.starts_with(b"Z"))
    ));
    let status = std::mem::ManuallyDrop::into_inner(shell).finish().unwrap();
    assert!(matches!(status, Some(WaitStatus::Exited(_, 0))) && !owned::lock().contains(&pid));
}

#[test]
fn finish_keeps_the_status_of_a_pty_shell_that_ends_by_itself() {
    use expectrl::process::unix::WaitStatus;
    let (mut log, mut cmd) = (Vec::new(), Command::new("sleep"));
    cmd.arg("0.3");
    let shell = super::Owned::spawn(cmd, std::io::Cursor::new(&mut log)).unwrap();
    let pid = shell.get_process().pid().as_raw();
    let status = shell.finish().unwrap();
    assert!(matches!(status, Some(WaitStatus::Exited(_, 0))) && !owned::lock().contains(&pid));
}
