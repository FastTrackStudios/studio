//! Sleeping on a word of the region until the other process changes it,
//! and waking it: a futex shared between processes on Linux, `__ulock` on
//! macOS (what libc++'s atomic waits use there). A wake never blocks. Off
//! those two, the sleeper naps and the wake does nothing.

use std::{sync::atomic::AtomicU32, time::Duration};

/// Sleep while `word` holds `seen`, up to `timeout`. May return early (a
/// wake, a signal, the word already changed): the caller looks again.
pub fn sleep_while(word: &AtomicU32, seen: u32, timeout: Duration) {
    imp::sleep_while(word, seen, timeout);
}

/// Wake whoever sleeps on `word`.
pub fn wake(word: &AtomicU32) {
    imp::wake(word);
}

#[cfg(target_os = "linux")]
mod imp {
    use std::{sync::atomic::AtomicU32, time::Duration};

    pub fn sleep_while(word: &AtomicU32, seen: u32, timeout: Duration) {
        let timeout = libc::timespec {
            tv_sec: timeout.as_secs() as libc::time_t,
            tv_nsec: timeout.subsec_nanos() as libc::c_long,
        };
        // SAFETY: a word of a mapping both processes share, alive while we
        // sleep on it; FUTEX_WAIT (not the private kind, so the other
        // process's wake finds it) reads it and sleeps only if it's `seen`.
        unsafe {
            libc::syscall(
                libc::SYS_futex,
                word.as_ptr(),
                libc::FUTEX_WAIT,
                seen,
                &timeout as *const libc::timespec,
            )
        };
    }

    pub fn wake(word: &AtomicU32) {
        // SAFETY: as above; FUTEX_WAKE only wakes, it never blocks.
        unsafe { libc::syscall(libc::SYS_futex, word.as_ptr(), libc::FUTEX_WAKE, 1) };
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::{ffi::c_void, sync::atomic::AtomicU32, time::Duration};

    /// Compare a 32-bit word and wait, the word shared between processes.
    const UL_COMPARE_AND_WAIT_SHARED: u32 = 3;

    unsafe extern "C" {
        // libSystem's, since macOS 10.12.
        fn __ulock_wait(operation: u32, address: *mut c_void, value: u64, timeout_us: u32) -> i32;
        fn __ulock_wake(operation: u32, address: *mut c_void, wake_value: u64) -> i32;
    }

    pub fn sleep_while(word: &AtomicU32, seen: u32, timeout: Duration) {
        let micros = u32::try_from(timeout.as_micros()).unwrap_or(u32::MAX).max(1);
        // SAFETY: a word of a mapping both processes share, alive while we
        // sleep on it; the call sleeps only while it holds `seen`.
        unsafe { __ulock_wait(UL_COMPARE_AND_WAIT_SHARED, word.as_ptr().cast(), u64::from(seen), micros) };
    }

    pub fn wake(word: &AtomicU32) {
        // SAFETY: as above; a wake never blocks (no sleeper is an error we ignore).
        unsafe { __ulock_wake(UL_COMPARE_AND_WAIT_SHARED, word.as_ptr().cast(), 0) };
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod imp {
    use std::{sync::atomic::AtomicU32, time::Duration};

    /// No word to sleep on: a nap.
    pub fn sleep_while(_: &AtomicU32, _: u32, timeout: Duration) {
        std::thread::sleep(timeout.min(Duration::from_micros(100)));
    }

    pub fn wake(_: &AtomicU32) {}
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{Arc, atomic::Ordering},
        time::Instant,
    };

    use super::*;

    #[test]
    fn a_word_that_already_changed_is_not_slept_on() {
        let word = AtomicU32::new(2);
        let started = Instant::now();
        sleep_while(&word, 1, Duration::from_secs(10));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_wake_ends_the_sleep_long_before_its_timeout() {
        let word = Arc::new(AtomicU32::new(0));
        let sleeper = {
            let word = Arc::clone(&word);
            std::thread::spawn(move || {
                let started = Instant::now();
                while word.load(Ordering::SeqCst) == 0 {
                    sleep_while(&word, 0, Duration::from_secs(10));
                }
                started.elapsed()
            })
        };
        word.store(1, Ordering::SeqCst);
        wake(&word);
        assert!(sleeper.join().unwrap() < Duration::from_secs(5));
    }
}
