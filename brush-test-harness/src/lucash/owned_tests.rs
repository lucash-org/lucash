//! Tests of the list of `owned`. No test sends a signal: each shell ends by itself.

use super::owned;
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Duration;

pub(super) fn within_5_seconds(mut done: impl FnMut() -> bool) -> bool {
    (0..500).any(|_| {
        std::thread::sleep(Duration::from_millis(10));
        done()
    })
}

#[test]
fn a_shell_is_listed_from_its_spawn_until_its_reap() {
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "read line"]).stdin(Stdio::piped());
    let mut child = owned::spawn(&mut cmd).unwrap();
    let pid = owned::id(child.id());
    assert!(
        owned::lock().contains(&pid)
            && owned::try_reap(&mut child).unwrap().is_none()
            && owned::lock().contains(&pid)
    );
    child.stdin.take().unwrap().write_all(b"\n").unwrap();
    assert!(within_5_seconds(|| owned::try_reap(&mut child)
        .unwrap()
        .is_some()));
    assert!(!owned::lock().contains(&pid));
}
