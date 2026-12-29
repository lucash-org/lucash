//! Tests of how the harness starts and ends a shell.

use std::os::unix::process::CommandExt;
use std::time::Duration;

#[test]
fn shell_does_not_run_when_it_cannot_get_a_session_of_its_own() {
    let marker = assert_fs::TempDir::new().unwrap();
    let ran = marker.path().join("ran");
    let mut cmd = std::process::Command::new("sh");
    cmd.arg("-c").arg(format!("touch '{}'", ran.display()));
    // SAFETY: the closure runs in the child between fork and exec. It only makes a syscall.
    unsafe {
        cmd.pre_exec(|| {
            let own = nix::unistd::Pid::from_raw(0);
            nix::unistd::setpgid(own, own)?;
            Ok(())
        });
    }
    crate::child::isolate(&mut cmd);
    let result = super::output::output(cmd, "", Duration::from_secs(10));
    assert!(
        result.is_err(),
        "the shell started outside a session of its own"
    );
    assert!(!ran.exists(), "the shell ran outside a session of its own");
}

#[test]
fn shell_is_reaped_only_after_its_output_closes() {
    let script = r#"pid=$$; ( n=0; i=0; while state=$(ps -o stat= -p "$pid"); do
      case "$state" in Z*) n=$((n + 1)); [ "$n" -ge 20 ] && { echo held; exit 0; } ;; *) n=0 ;; esac
      i=$((i + 1)); [ "$i" -gt 500 ] && { echo "no exit"; exit 0; }; sleep 0.02; done; echo reaped ) &
      exit 0"#;
    let (finished, _) = super::output_limit_tests::run("sh", script, "", 15);
    assert_eq!(
        String::from_utf8_lossy(&finished.output.stdout).trim(),
        "held"
    );
}

#[test]
fn a_run_at_its_limit_fails_its_test_case() {
    let mut oracle = crate::comparison::OracleComparison::ignored();
    let mut test = crate::comparison::TestComparison::skipped();
    assert!(!oracle.is_failure() && !test.is_failure());
    (oracle.timed_out, test.timed_out) = (true, true);
    assert!(oracle.is_failure() && test.is_failure());
}
