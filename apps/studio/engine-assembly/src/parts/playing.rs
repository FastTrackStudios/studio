//! A project played as it's handed over: for an app that keeps the song
//! itself (Keyflow's charts, a browser's copy) and has the engine play it.
//! The engine opens no session and names no file, so nothing is saved.

use std::path::Path;

#[allow(unused_imports)]
use crate::*;

use project::Project as _;

/// How many of a song's changes the document takes at once: a big song
/// whole (28 000) takes 2 GB for a moment, which a phone stops the app for.
const AT_ONCE: usize = 256;

/// Why a project handed over isn't played.
#[derive(Debug, thiserror::Error)]
pub enum NotPlayed {
    /// A session is open here: what is handed over would be saved into it.
    #[error("a session is open in this engine")]
    SessionOpen,
    #[error(transparent)]
    Refused(#[from] project::ProjectError),
}

impl Engine {
    /// Play `project`, its media under `media`, from now on: only what
    /// differs from what's played already changes, so an edit is heard as an
    /// edit is, the rest playing on. Stopped or playing, where it is.
    /// A song with another folder is another song: it starts over.
    ///
    /// # Errors
    ///
    /// A session is open here, or the project isn't one.
    pub fn play_project(&self, project: &ProjectState, media: &Path) -> Result<(), NotPlayed> {
        if self.session_folder().is_some() {
            return Err(NotPlayed::SessionOpen);
        }
        let mut now = self.project.state();
        let folder = media.to_string_lossy();
        let moved = {
            let last = self.media_folder.lock().unwrap_or_else(PoisonError::into_inner);
            *last != folder && !(folder.is_empty() && *last == ".")
        };
        if moved {
            // Another song: it starts from nothing. A recording of the same
            // name in its folder is another one, opened again; and what the
            // last song's changes keep to be undone by is let go.
            self.session.start_over();
            self.media_in(media);
            now = self.project.state();
        }
        let changes = session_text::changes(&now, project);
        if changes.len() > AT_ONCE {
            // One change to who hears of it, and one step.
            self.project.begin_group();
            let done = changes.chunks(AT_ONCE).try_for_each(|some| self.project.execute_all(some.to_vec()));
            self.project.end_group();
            done?;
        } else if !changes.is_empty() {
            self.project.execute_all(changes)?;
        }
        Ok(())
    }

    /// Whether the song plays a click of its own (a click track): the
    /// metronome is off for it.
    pub fn song_has_a_click(&self) -> bool {
        chart_playback::has_its_own_click(&self.project.state())
    }

    /// The metronome, when it's on, only on the beats from `span`'s start to
    /// its end (a count-in's), or on every beat.
    pub fn click_only_between(&self, span: Option<(time::Seconds, time::Seconds)>) {
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).metronome.only_between(span);
    }

    /// The sound card closed for now, the engine kept as it is: on a phone,
    /// behind the others with nothing playing, where an open card would keep
    /// the app awake. Another output than a card has nothing to rest.
    ///
    /// # Errors
    ///
    /// The card's thread is gone.
    pub fn rest_output(&self) -> Result<(), DeviceError> {
        match &mut *self.device.lock().unwrap_or_else(PoisonError::into_inner) {
            Device::SoundCard(card) => card.rest(),
            _ => Ok(()),
        }
    }

    /// The sound card opened again after [`rest_output`](Self::rest_output),
    /// or after the system closed it (a phone call).
    ///
    /// # Errors
    ///
    /// It doesn't open: the next call tries again.
    pub fn wake_output(&self) -> Result<(), DeviceError> {
        match &mut *self.device.lock().unwrap_or_else(PoisonError::into_inner) {
            Device::SoundCard(card) => card.wake(),
            _ => Ok(()),
        }
    }

    /// Whether played slower or faster the recordings keep their pitch
    /// (practising), or go down and up with it (varispeed).
    pub fn keep_pitch(&self, on: bool) {
        if let Err(why) = self.move_transport(transport::TransportAction::SetPlayPreservePitch { on }) {
            tracing::warn!(%why, on, "whether pitch is preserved wasn't set");
        }
    }
}
