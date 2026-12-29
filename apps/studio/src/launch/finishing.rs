//! The end of a Studio with windows, however it comes: the last window
//! closed, the Mac's Quit (which ends the process from inside AppKit, `main`
//! never returned to), a signal (a logout, `kill`), or `exit` called from
//! somewhere. Each finishes the engine first ([`studio_engine::Engine::finish`]):
//! the recording stopped and in its song, every edit in its file. Once, and
//! for a bounded time: a plug-in or a disk that never answers doesn't keep the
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

use crate::launcher::FolderLocks;

/// Normal shutdown bound. An outstanding write gets the same grace
/// period as a control socket confirmation.
const AT_MOST: Duration = Duration::from_secs(5);

// layout:allow(static) an exit handler is given nothing: what it finishes is found here
static ENGINE: Mutex<Option<(Arc<Engine>, FolderLocks)>> = Mutex::new(None);

// layout:allow(static) a signal handler is given nothing: the pipe that wakes the thread that ends the app
static WAKE: AtomicI32 = AtomicI32::new(-1);

/// From now on, however this process ends, `engine` is finished first, with
/// the song it has open in `locks` said to be closing.
pub fn however_it_ends(engine: Arc<Engine>, locks: FolderLocks) {
    extern "C" fn at_exit() {
        // Nothing may unwind into C.
        let _ = std::panic::catch_unwind(finish);
    }
    *ENGINE.lock().unwrap_or_else(PoisonError::into_inner) = Some((engine, locks));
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
    let Some((engine, locks)) = engine.take() else { return };
    locks.closing();
    crate::machines::ends(&engine);
    let folder = engine.session_folder().unwrap_or_default();
    let choice = crate::screen::pending::shown();
    let pending = choice.is_some() || crate::screen::pending::writing() || engine.saving_for().is_some() || !engine.safe_to_close();
    let discard = crate::closing::approved() && pending;
    let limit = if discard {
        Duration::from_secs(1)
    } else if pending {
        eprintln!("studio: waiting for the drive to save recent edits in {}", folder.display());
        Duration::from_secs(30)
    } else {
        AT_MOST
    };
    let (send, received) = mpsc::channel();
    if pending && !discard {
        let saving = engine.clone();
        let song = folder.clone();
        // Preserve the in-memory choice before finish can block on a flush.
        // A stalled state drive must not consume the song's entire grace time.
        within(Duration::from_secs(2), move || {
            let result = (|| -> std::io::Result<_> {
                let root = dirs::state_dir()
                    .or_else(dirs::data_local_dir)
                    .ok_or_else(|| std::io::Error::other("no local state folder"))?
                    .join("Session/Recovery");
                std::fs::create_dir_all(&root)?;
                let name = song.file_name().unwrap_or_default().to_string_lossy();
                let dir = tempfile::Builder::new().prefix(&format!("{name} ")).tempdir_in(&root)?;
                let record =
                    saving.emergency_record(dir.path(), choice.as_ref().map(|(base, state)| (base.0.as_slice(), state.as_ref())))?;
                let path = dir.keep();
                std::fs::File::open(&root)?.sync_all()?;
                eprintln!("studio: shutdown recovery for {} in {}", song.display(), path.display());
                Ok((record, path))
            })();
            let _ = send.send(result);
        });
    }
    let last = engine.clone();
    let ended = within(limit, move || {
        crate::screen::pending::drain();
        crate::kept_view::finish();
        last.finish();
    });
    let saved = ended && engine.safe_to_close() && crate::screen::pending::shown().is_none();
    match received.try_recv() {
        Ok(Ok((record, path))) if saved => {
            if record.retire().is_ok() {
                let _ = std::fs::remove_dir(path);
            }
        }
        Ok(Ok((_, path))) => eprintln!("studio: latest edits to {} remain in {}", folder.display(), path.display()),
        result if !saved => {
            let why = match result {
                Ok(Err(why)) => why.to_string(),
                _ if discard => "close confirmed".to_owned(),
                _ => "shutdown deadline reached".to_owned(),
            };
            eprintln!(
                "studio: edits since the last confirmed write to {} may have been lost ({why})",
                folder.display()
            );
        }
        _ => {}
    }
}

/// Whether this Studio opened windows: [`however_it_ends`] listens for
/// signals from then on.
#[cfg(target_os = "linux")]
pub fn had_windows() -> bool {
    WAKE.load(Ordering::Relaxed) >= 0
}

/// The last line of a Studio that had windows, everything finished and
/// dropped: ended without the exit handlers. The graphics driver's own
/// threads still have the windows kept for it (a closed one's swapchain is
/// never destroyed), and its handler takes what they use from under them.
#[cfg(target_os = "linux")]
pub fn end(well: bool) -> ! {
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
    // SAFETY: ends the process, nothing after it.
    unsafe { libc::_exit(i32::from(!well)) }
}

/// Ended from another thread than the windows', which is still running:
/// everything finished, then without the exit handlers, which would take
/// what it draws with from under it.
pub fn end_beside_the_windows() -> ! {
    finish();
    // SAFETY: ends the process, nothing after it.
    unsafe { libc::_exit(0) }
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
            libc::signal(signal, libc::SIG_DFL);
            libc::write(to, [1u8].as_ptr().cast(), 1);
        }
    }
    let (mut from, to) = std::io::pipe()?;
    std::thread::Builder::new().name("signals".into()).spawn(move || {
        use std::io::Read as _;
        if from.read_exact(&mut [0u8]).is_ok() {
            eprintln!("studio: told to end");
            end_beside_the_windows();
        }
    })?;
    WAKE.store(to.into_raw_fd(), Ordering::Relaxed);
    for signal in [libc::SIGTERM, libc::SIGINT] {
        // SAFETY: the handler makes signal-safe calls only.
        unsafe { libc::signal(signal, woken as *const () as libc::sighandler_t) };
    }
    Ok(())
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
