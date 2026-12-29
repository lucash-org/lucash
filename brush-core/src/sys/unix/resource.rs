//! Resource utilities

use crate::error;

/// Returns the user and system CPU time used by the current process;
/// expressed as a tuple containing user time and system time, in that order.
pub fn get_self_user_and_system_time()
-> Result<(std::time::Duration, std::time::Duration), error::Error> {
    let usage = nix::sys::resource::getrusage(nix::sys::resource::UsageWho::RUSAGE_SELF)?;
    Ok((
        convert_rusage_time(usage.user_time()),
        convert_rusage_time(usage.system_time()),
    ))
}

/// Returns the user and system CPU time used by child processes; expressed
/// as a tuple containing user time and system time, in that order.
pub fn get_children_user_and_system_time()
-> Result<(std::time::Duration, std::time::Duration), error::Error> {
    let usage = nix::sys::resource::getrusage(nix::sys::resource::UsageWho::RUSAGE_CHILDREN)?;
    Ok((
        convert_rusage_time(usage.user_time()),
        convert_rusage_time(usage.system_time()),
    ))
}

const fn convert_rusage_time(time: nix::sys::time::TimeVal) -> std::time::Duration {
    #[allow(clippy::cast_sign_loss)]
    #[allow(clippy::cast_possible_truncation)]
    std::time::Duration::new(time.tv_sec() as u64, time.tv_usec() as u32 * 1000)
}

/// The soft limit of open files that the user set, while the shell runs with a higher one. Its
/// lock also covers each change of the limit, so that raises and `ulimit` do not race.
static USER_OPEN_FILES: std::sync::Mutex<Option<nix::libc::rlim_t>> = std::sync::Mutex::new(None);

/// The number of raises so far, so that an operation that failed during another raise tries
/// again.
static RAISES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The soft limit of `USER_OPEN_FILES`, for a child to read between fork and exec, where it
/// cannot take a lock. It is `NO_USER_LIMIT` while the shell has not raised its own limit. A
/// raise writes it before it changes the limit, so a child that has the raised limit sees it.
static USER_SOFT_LIMIT: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(NO_USER_LIMIT);

/// No soft limit can have this value while it is below the hard limit, as a raised one is.
const NO_USER_LIMIT: u64 = u64::MAX;

fn user_open_files_lock() -> std::sync::MutexGuard<'static, Option<nix::libc::rlim_t>> {
    USER_OPEN_FILES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Runs `op`, and when it fails because the process has as many open files as its soft limit
/// allows, raises that limit toward the hard limit and runs `op` again. The shell runs its
/// subshells, substitutions, and pipeline stages in its own process, so it holds the files of
/// what bash runs in many processes.
pub(crate) fn with_more_open_files<T>(
    mut op: impl FnMut() -> std::io::Result<T>,
) -> std::io::Result<T> {
    use std::sync::atomic::Ordering;
    loop {
        let raises = RAISES.load(Ordering::Acquire);
        match op() {
            Err(err)
                if err.raw_os_error() == Some(nix::libc::EMFILE)
                    && (RAISES.load(Ordering::Acquire) != raises || raise_open_files()) => {}
            result => return result,
        }
    }
}

/// Raises the soft limit of open files toward the hard limit: by doubling it, or by a smaller
/// step where the system caps it below the hard limit, as macOS does. Returns whether it rose.
#[expect(
    clippy::significant_drop_tightening,
    reason = "the lock covers the change of the limit"
)]
fn raise_open_files() -> bool {
    use nix::sys::resource::{Resource, getrlimit, setrlimit};
    let mut user = user_open_files_lock();
    let Ok((soft, hard)) = getrlimit(Resource::RLIMIT_NOFILE) else {
        return false;
    };
    let first = user.is_none();
    if first {
        USER_SOFT_LIMIT.store(limit_to_u64(soft), std::sync::atomic::Ordering::Release);
    }
    let mut step = soft.min(hard.saturating_sub(soft));
    while step > 0 {
        if setrlimit(Resource::RLIMIT_NOFILE, soft + step, hard).is_ok() {
            user.get_or_insert(soft);
            RAISES.fetch_add(1, std::sync::atomic::Ordering::Release);
            return true;
        }
        step /= 2;
    }
    if first {
        USER_SOFT_LIMIT.store(NO_USER_LIMIT, std::sync::atomic::Ordering::Release);
    }
    false
}

/// Gives a child, between fork and exec, the soft limit of open files that the user set, if the
/// shell raised its own. It reads the limit as it was at the fork. It takes no lock and
/// allocates nothing, so it is safe after a fork.
pub(crate) fn restore_user_open_files() -> std::io::Result<()> {
    use nix::sys::resource::{Resource, getrlimit, setrlimit};
    let soft = USER_SOFT_LIMIT.load(std::sync::atomic::Ordering::Acquire);
    if soft == NO_USER_LIMIT {
        return Ok(());
    }
    let (_, hard) = getrlimit(Resource::RLIMIT_NOFILE)?;
    setrlimit(Resource::RLIMIT_NOFILE, u64_to_limit(soft).min(hard), hard)?;
    Ok(())
}

/// Returns the soft and hard limits of open files as the user set them.
pub fn open_files_limit() -> std::io::Result<(u64, u64)> {
    let user = user_open_files_lock();
    let (soft, hard) = nix::sys::resource::getrlimit(nix::sys::resource::Resource::RLIMIT_NOFILE)?;
    Ok((limit_to_u64(user.unwrap_or(soft)), limit_to_u64(hard)))
}

/// Sets the limits of open files that the user asks for, which ends a raise of the shell's own.
#[expect(
    clippy::significant_drop_tightening,
    reason = "the lock covers the change of the limit"
)]
pub fn set_open_files_limit(soft: u64, hard: u64) -> std::io::Result<()> {
    let mut user = user_open_files_lock();
    nix::sys::resource::setrlimit(
        nix::sys::resource::Resource::RLIMIT_NOFILE,
        u64_to_limit(soft),
        u64_to_limit(hard),
    )?;
    *user = None;
    USER_SOFT_LIMIT.store(NO_USER_LIMIT, std::sync::atomic::Ordering::Release);
    Ok(())
}

/// Converts a limit of the platform, which is signed on FreeBSD, to the `u64` of `ulimit`.
#[allow(
    clippy::useless_conversion,
    clippy::unnecessary_fallible_conversions,
    reason = "rlim_t is u64 on Linux and macOS, and i64 on FreeBSD"
)]
fn limit_to_u64(limit: nix::libc::rlim_t) -> u64 {
    u64::try_from(limit).unwrap_or(u64::MAX)
}

/// Converts a `u64` limit of `ulimit` to a limit of the platform, which is signed on FreeBSD.
#[allow(
    clippy::useless_conversion,
    clippy::unnecessary_fallible_conversions,
    reason = "rlim_t is u64 on Linux and macOS, and i64 on FreeBSD"
)]
fn u64_to_limit(limit: u64) -> nix::libc::rlim_t {
    nix::libc::rlim_t::try_from(limit).unwrap_or(nix::libc::rlim_t::MAX)
}

#[cfg(test)]
mod tests {
    use crate::sys::unix::commands::CommandFgControlExt as _;
    use nix::sys::resource::{Resource, getrlimit, setrlimit};

    const IN_OWN_PROCESS: &str = "BRUSH_RESOURCE_TEST_IN_OWN_PROCESS";

    /// Runs the test `name` again in a process of its own, where it can change the limits of
    /// the process. Returns whether this process is that one.
    fn in_own_process(name: &str) -> bool {
        if std::env::var_os(IN_OWN_PROCESS).is_some() {
            return true;
        }
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--test-threads=1"])
            .env(IN_OWN_PROCESS, "1")
            .status()
            .unwrap();
        assert!(status.success(), "{name} failed in a process of its own");
        false
    }

    #[test]
    fn a_program_composed_before_a_raise_gets_the_user_limit() {
        if !in_own_process(
            "sys::unix::resource::tests::a_program_composed_before_a_raise_gets_the_user_limit",
        ) {
            return;
        }
        let (_, hard) = getrlimit(Resource::RLIMIT_NOFILE).unwrap();
        assert!(hard > 64, "the hard limit is too low for the test");
        setrlimit(Resource::RLIMIT_NOFILE, 64, hard).unwrap();
        let mut command = std::process::Command::new("sh");
        command.args(["-c", "ulimit -Sn"]);
        command.keep_user_open_files();

        assert!(super::raise_open_files());
        let output = command.output().unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "64");
    }

    /// A program forked between the two steps of `ulimit -Sn 80`, after `setrlimit` and before
    /// the saved soft limit is cleared, gets the soft limit from before the change or after it,
    /// never the limit that the shell raised for itself.
    #[test]
    fn a_program_forked_while_ulimit_runs_gets_the_old_or_the_new_limit() {
        if !in_own_process(
            "sys::unix::resource::tests::a_program_forked_while_ulimit_runs_gets_the_old_or_the_new_limit",
        ) {
            return;
        }
        let (_, hard) = getrlimit(Resource::RLIMIT_NOFILE).unwrap();
        assert!(hard > 128, "the hard limit is too low for the test");
        setrlimit(Resource::RLIMIT_NOFILE, 64, hard).unwrap();
        assert!(super::raise_open_files());
        setrlimit(Resource::RLIMIT_NOFILE, 80, hard).unwrap();
        let mut command = std::process::Command::new("sh");
        command.args(["-c", "ulimit -Sn"]);
        command.keep_user_open_files();
        let output = command.output().unwrap();
        let soft = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        assert!(
            soft == "64" || soft == "80",
            "the program got the soft limit {soft}"
        );
    }
}
