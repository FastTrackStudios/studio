//! How many files the app may hold open. A song opens a sandboxed host for
//! each plug-in, each with its socket and pipes, so a mix of a hundred
//! plug-ins needs far more than the 256 macOS gives an app by default
//! (launchd's `maxfiles`, and a shell's `ulimit -n`): past it, the next host
//! can't be reached ("Too many open files") and the app stops. Raised once,
//! first in `main`, to what the system allows.

/// The most a process may ask for on macOS: `setrlimit` refuses more than
/// `OPEN_MAX` even when the hard limit says unlimited.
const MOST: u64 = 10_240;

/// The soft limit to ask for, from the `soft` and `hard` limits there are
/// now; none when the soft one is already as high as it may go.
#[must_use]
pub fn wanted(soft: u64, hard: u64) -> Option<u64> {
    let most = hard.min(MOST);
    (soft < most).then_some(most)
}

/// Raises this process's open-files limit (its soft limit, up to the hard
/// one). Returns the limit before and after.
///
/// # Errors
/// The system's refusal to read or change the limit.
#[cfg(unix)]
#[allow(clippy::useless_conversion, reason = "rlim_t can be narrower than u64 on 32-bit Unix.")]
pub fn raise() -> std::io::Result<(u64, u64)> {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: `limit` is a valid `rlimit` for the call to write.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let before = u64::from(limit.rlim_cur);
    let Some(after) = wanted(before, u64::from(limit.rlim_max)) else {
        return Ok((before, before));
    };
    limit.rlim_cur = after as libc::rlim_t;
    // SAFETY: `limit` is a valid `rlimit`, its soft limit within its hard one.
    if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &raw const limit) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok((before, after))
}

/// No such limit to raise here.
///
/// # Errors
/// None.
#[cfg(not(unix))]
pub fn raise() -> std::io::Result<(u64, u64)> {
    Ok((0, 0))
}
