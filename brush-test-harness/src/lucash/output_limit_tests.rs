//! Tests of how the harness ends a run at its limit. Each fixture signals only itself or its
//! own group; a process outside the group ends by itself.

use std::time::{Duration, Instant};

type Run = (super::output::Finished, Duration);

/// Runs `script` with `shell` in a session of its own, and returns how it finished and when.
pub(super) fn run(shell: &str, script: &str, input: &str, seconds: u64) -> Run {
    let mut cmd = std::process::Command::new(shell);
    cmd.arg("-c").arg(script);
    crate::child::isolate(&mut cmd);
    let start = Instant::now();
    let finished = super::output::output(cmd, input, Duration::from_secs(seconds)).unwrap();
    (finished, start.elapsed())
}

#[test]
fn a_shell_that_does_not_end_by_the_limit_is_ended_and_marked() {
    let (finished, elapsed) = run("sh", "exec sleep 30", "", 1);
    assert!(finished.timed_out);
    assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
}

#[test]
fn a_shell_that_exits_0_while_its_child_holds_the_output_is_marked() {
    let (finished, elapsed) = run("sh", "sleep 30 & exit 0", "", 1);
    assert!(finished.timed_out, "passed as {:?}", finished.output.status);
    assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
}

#[test]
fn a_process_outside_the_group_does_not_keep_the_harness_past_the_limit() {
    let input = "x".repeat(1 << 20);
    let (finished, elapsed) = run("bash", "set -m; sleep 3 & exit 0", &input, 1);
    assert!(finished.timed_out);
    assert!(elapsed < Duration::from_millis(2500), "{elapsed:?}");
}

#[test]
fn input_that_the_shell_does_not_read_does_not_keep_the_harness() {
    let (finished, elapsed) = run("sh", "exit 0", &"x".repeat(1 << 20), 10);
    assert!(!finished.timed_out && finished.output.status.success());
    assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
}
