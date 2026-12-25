//! The end of a Studio with windows, however it comes: the last window
//! closed, the Mac's Quit (which ends the process from inside AppKit, `main`
//! never returned to), a signal (a logout, `kill`), or `exit` called from
//! somewhere. Each finishes the engine first ([`studio_engine::Engine::finish`]):
//! the recording stopped and in its song, every edit in its file. Once, and
//! for [`AT_MOST`]: a plug-in or a disk that never answers doesn't keep the
//! app from ending.

use std::{
    os::fd::{IntoRawFd as _, RawFd},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicI32, Ordering},
        mpsc,
    },
    time::Duration,
};

use studio_engine::Engine;

/// The longest the end waits for the engine.
const AT_MOST: Duration = Duration::from_secs(5);

// layout:allow(static) an exit handler is given nothing: what it finishes is found here
static ENGINE: Mutex<Option<Arc<Engine>>> = Mutex::new(None);

// layout:allow(static) a signal handler is given nothing: the pipe that wakes the thread that ends the app
static WAKE: AtomicI32 = AtomicI32::new(-1);

/// From now on, however this process ends, `engine` is finished first.
pub fn however_it_ends(engine: Arc<Engine>) {
    extern "C" fn at_exit() {
        // Nothing may unwind into C.
        let _ = std::panic::catch_unwind(finish);
    }
    *ENGINE.lock().unwrap_or_else(PoisonError::into_inner) = Some(engine);
    // SAFETY: a plain function, there for as long as the process.
    if unsafe { libc::atexit(at_exit) } != 0 {
        tracing::warn!("no exit handler: quitting from the menu may not wait for the last edits");
    }
    if let Err(why) = on_signals() {
        tracing::warn!(%why, "signals not listened for: one ends Studio at once");
    }
}

/// Finish the engine, if it hasn't been: a second caller waits for the first.
pub fn finish() {
    let mut engine = ENGINE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(engine) = engine.take() {
        let finishing = engine.clone();
        if !within(AT_MOST, move || finishing.finish()) {
            say(&format!(
                "studio: ended before everything was written: {} seconds weren't enough",
                AT_MOST.as_secs()
            ));
        }
        // On a thread of its own too: the one that's exiting has no
        // thread-locals left, which tracing needs.
        within(Duration::from_secs(1), move || super::lights_end(&engine));
    }
}

/// `line` on stderr, if that's still there: it isn't once the terminal
/// closed, and `eprintln!` would panic in the middle of the ending.
pub(super) fn say(line: &str) {
    use std::io::Write as _;
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// `work` done on a thread of its own, waited for `at_most`; whether it was
/// done by then.
fn within(at_most: Duration, work: impl FnOnce() + Send + 'static) -> bool {
    let (done, wait) = mpsc::channel();
    std::thread::Builder::new()
        .name("finishing".into())
        .spawn(move || {
            work();
            // Nobody waiting any more is fine: the app is ending.
            let _ = done.send(());
        })
        .is_ok_and(|_| wait.recv_timeout(at_most).is_ok())
}

/// SIGTERM and SIGINT finish the engine, then end the process. A second one
/// ends it at once.
fn on_signals() -> std::io::Result<()> {
    extern "C" fn woken(signal: libc::c_int) {
        let to: RawFd = WAKE.load(Ordering::Relaxed);
        // SAFETY: both calls are signal-safe; the pipe's end is never closed.
        unsafe {
            // A shell and the terminal each say it hung up: the second
            // isn't somebody insisting.
            libc::signal(signal, if signal == libc::SIGHUP { libc::SIG_IGN } else { libc::SIG_DFL });
            libc::write(to, [1u8].as_ptr().cast(), 1);
        }
    }
    let (mut from, to) = std::io::pipe()?;
    std::thread::Builder::new().name("signals".into()).spawn(move || {
        use std::io::Read as _;
        if from.read_exact(&mut [0u8]).is_ok() {
            say("studio: told to end");
            finish();
            // The windows' thread is still running: ended without the exit
            // handlers, which would take what it draws with from under it.
            // SAFETY: ends the process, nothing after it.
            unsafe { libc::_exit(0) };
        }
    })?;
    WAKE.store(to.into_raw_fd(), Ordering::Relaxed);
    on_hang_up(woken);
    for signal in [libc::SIGTERM, libc::SIGINT] {
        // SAFETY: the handler makes signal-safe calls only.
        unsafe { libc::signal(signal, woken as *const () as libc::sighandler_t) };
    }
    Ok(())
}

/// `ends` for a terminal closed (or an ssh session gone) under the app; not
/// under `nohup`, which asks to go on.
pub(super) fn on_hang_up(ends: extern "C" fn(libc::c_int)) {
    // SAFETY: both handlers given make signal-safe calls only; a signal
    // that was ignored is again.
    unsafe {
        if libc::signal(libc::SIGHUP, ends as *const () as libc::sighandler_t) == libc::SIG_IGN {
            libc::signal(libc::SIGHUP, libc::SIG_IGN);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_waits_for_the_work_and_not_for_ever() {
        let (told, heard) = mpsc::channel();
        assert!(within(Duration::from_secs(60), move || told.send(()).unwrap()));
        assert!(heard.try_recv().is_ok(), "done before the end went on");
        // Work that never ends: the thread waits for a sender kept here.
        let (never, waits) = mpsc::channel::<()>();
        assert!(!within(Duration::from_millis(1), move || {
            let _ = waits.recv();
        }));
        drop(never);
    }

    #[test]
    fn work_that_panics_ends_too() {
        assert!(!within(Duration::from_secs(60), || panic!("as a plug-in's host might")));
    }
}
