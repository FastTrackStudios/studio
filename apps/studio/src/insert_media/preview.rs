//! What the browser's row sounds like, before it's kept: worked out off the
//! window's thread by the engine, on a copy of the song.
use super::*;
use render::{AuditionCommand, AuditionSource};

/// What's heard.
pub(crate) enum Try {
    Source(AuditionSource),
    /// `track` as it would be after these.
    On(TrackId, Vec<project::ProjectAction>),
}

impl Try {
    pub(crate) fn file(path: &Path) -> Try {
        Try::Source(AuditionSource::File {
            path: path.to_string_lossy().into_owned(),
        })
    }
}

/// Whatever is heard ends.
pub(crate) fn stop(screen: &Screen) {
    if let Some(hub) = &screen.platform.hub {
        hub.borrow().engine().audition.stop();
    }
}

/// `what` is heard, in place of what was.
pub(crate) fn hear(screen: &Screen, what: Try) {
    let Some(hub) = &screen.platform.hub else { return };
    let engine = hub.borrow().engine().clone();
    let generation = engine.audition.stop();
    let at = screen.timeline.peek().presence.edit_cursor;
    let work = move || match what {
        Try::Source(source) => {
            let command = AuditionCommand::Play {
                source,
                at,
                match_song: true,
            };
            engine.run_audition_as(generation, &command)
        }
        Try::On(track, actions) => engine.run_edit_audition(generation, track, &actions, at),
    };
    let mut refused = screen.refused;
    let (tx, rx) = std::sync::mpsc::channel();
    if let Err(e) = std::thread::Builder::new()
        .name("media-preview".into())
        .spawn(move || drop(tx.send(work())))
    {
        refused.set(Some(e.to_string()));
        return;
    }
    spawn(async move {
        loop {
            match rx.try_recv() {
                Ok(Err(why)) => {
                    refused.set(Some(why));
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => futures_timer::Delay::new(std::time::Duration::from_millis(40)).await,
                _ => return,
            }
        }
    });
}
