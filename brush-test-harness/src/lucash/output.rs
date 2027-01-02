//! The run of a shell with piped streams. The shell is reaped only after its stdout and stderr
//! close, so that a child that holds them cannot signal another process with the shell's ID.

pub(crate) use super::finished::Finished;
use super::pipes::{end_group, read};
use std::io::{Result, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Runs `cmd`, which `child::isolate` made a group leader, with `input` on its stdin. At the
/// limit, it kills the group while the shell is not reaped, then reaps the shell. It does not
/// wait for a process outside the group that holds a pipe: that pipe's thread ends with it.
pub(crate) fn output(mut cmd: Command, input: &str, limit: Duration) -> Result<Finished> {
    let deadline = Instant::now() + limit;
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = super::owned::spawn(cmd.stderr(Stdio::piped()))?;
    let (stdin, input) = (child.stdin.take(), input.to_owned());
    std::thread::spawn(move || stdin.map(|mut stdin| stdin.write_all(input.as_bytes())));
    let (stdout, stderr) = (read(child.stdout.take()), read(child.stderr.take()));
    let left = || deadline.saturating_duration_since(Instant::now());
    if let (Ok(stdout), Ok(stderr)) = (stdout.recv_timeout(left()), stderr.recv_timeout(left())) {
        let (stdout, stderr) = match (stdout, stderr) {
            (Ok(stdout), Ok(stderr)) => (stdout, stderr),
            (Err(error), _) | (_, Err(error)) => return end_group(&mut child).and(Err(error)),
        };
        while Instant::now() < deadline {
            if let Some(status) = super::owned::try_reap(&mut child)? {
                return Ok(Finished::in_time(status, stdout, stderr));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    Ok(Finished::at_limit(end_group(&mut child)?))
}
