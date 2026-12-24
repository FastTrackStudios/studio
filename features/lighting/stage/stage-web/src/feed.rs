//! What lights the stage, a frame at a time.
//!
//! Three sources, the first that has anything winning:
//!
//! 1. **The page's own lighting engine** (the browser runs Ignition: its
//!    desk, busk and effects in the page), writing its universes into
//!    [`Feed::engine`] in-process, or posting them to the stage's page
//!    ([`Feed::heard_engine`], held as a remote's are).
//! 2. **A remote Studio's frames**, while they keep arriving: the machine
//!    holding Lights sends what it puts on the wire over a WebSocket (this
//!    page as a controller). [`take_frames`] reads one message.
//! 3. **The song's show**, while the set just plays: for now the venue's
//!    recording, played at the song's seconds (looped on the clock when no
//!    song plays). **Stand-in (M1)**: the song's own cooked show replaces
//!    it once the session's lighting items are cooked in the browser.

use stage_3d::DmxUniverses;
use stage_3d::recording::Recording;

/// How long a remote's last frame keeps the stage its own, ms.
pub const REMOTE_HOLDS_MS: f64 = 2000.0;

/// What lights the stage now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lit {
    /// The page's own lighting engine.
    Engine,
    /// A remote Studio's frames.
    Remote,
    /// The song's show (the recording, M1).
    Show,
    /// Nothing yet.
    Dark,
}

impl Lit {
    /// Its name in the page's `data-fed` mark.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Lit::Engine => "engine",
            Lit::Remote => "remote",
            Lit::Show => "show",
            Lit::Dark => "dark",
        }
    }

    /// The words the tab shows.
    #[must_use]
    pub const fn words(self) -> &'static str {
        match self {
            Lit::Engine => "this page's Ignition",
            Lit::Remote => "the Lights holder's frames",
            Lit::Show => "the song's show",
            Lit::Dark => "dark",
        }
    }
}

/// The stage's universes and where they're written from.
#[derive(Default)]
pub struct Feed {
    /// What the stage draws: the renderer reads these.
    pub stage: DmxUniverses,
    /// The page's lighting engine's universes, when it runs.
    pub engine: Option<DmxUniverses>,
    /// What a remote sent, and when its last frame came (ms, the page's clock).
    pub remote: DmxUniverses,
    remote_at: Option<f64>,
    /// What the page's engine posted, and when.
    posted: DmxUniverses,
    posted_at: Option<f64>,
    recording: Option<Recording>,
}

impl Feed {
    /// A feed drawing into `stage`, with `recording` for the song's show.
    #[must_use]
    pub fn new(stage: DmxUniverses, recording: Option<Recording>) -> Feed {
        Feed {
            stage,
            recording,
            ..Feed::default()
        }
    }

    /// A remote's message arrived at `now` (ms): its frames are taken.
    pub fn heard(&mut self, message: &[u8], now: f64) {
        if take_frames(message, &self.remote) > 0 {
            self.remote_at = Some(now);
        }
    }

    /// The page's engine posted frames at `now` (ms): the same wire as a
    /// remote's.
    pub fn heard_engine(&mut self, message: &[u8], now: f64) {
        if take_frames(message, &self.posted) > 0 {
            self.posted_at = Some(now);
        }
    }

    /// The stage's universes for `now` (ms, the page's clock), the song at
    /// `song` seconds if one is playing: written, and what wrote them.
    pub fn step(&mut self, now: f64, song: Option<f64>) -> Lit {
        if let Some(engine) = &self.engine {
            copy(engine, &self.stage);
            return Lit::Engine;
        }
        if self.posted_at.is_some_and(|at| now - at < REMOTE_HOLDS_MS) {
            copy(&self.posted, &self.stage);
            return Lit::Engine;
        }
        if self.remote_at.is_some_and(|at| now - at < REMOTE_HOLDS_MS) {
            copy(&self.remote, &self.stage);
            return Lit::Remote;
        }
        let Some(recording) = &self.recording else { return Lit::Dark };
        let seconds = song.unwrap_or(now / 1000.0).max(0.0);
        let frame = recording.frame_at(std::time::Duration::from_secs_f64(seconds));
        for (universe, levels) in recording.levels(frame) {
            self.stage.write_universe(universe, levels);
        }
        Lit::Show
    }
}

impl std::fmt::Debug for Feed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Feed")
            .field("engine", &self.engine.is_some())
            .field("remote_at", &self.remote_at)
            .field("recording", &self.recording.is_some())
            .finish_non_exhaustive()
    }
}

fn copy(from: &DmxUniverses, to: &DmxUniverses) {
    for (universe, levels) in from.snapshot() {
        to.write_universe(universe, &levels);
    }
}

/// One remote message into `into`: each universe as its number (u16, little
/// endian) and its 512 levels, one after another. Returns how many
/// universes it held; a short tail is ignored.
pub fn take_frames(message: &[u8], into: &DmxUniverses) -> usize {
    const ONE: usize = 2 + stage_3d::dmx::UNIVERSE_LEN;
    message
        .as_chunks::<ONE>()
        .0
        .iter()
        .filter_map(|chunk| {
            let (number, levels) = chunk.split_first_chunk::<2>()?;
            into.write_universe(u16::from_le_bytes(*number), levels);
            Some(())
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(universe: u16, level: u8) -> Vec<u8> {
        let mut bytes = universe.to_le_bytes().to_vec();
        bytes.extend(std::iter::repeat_n(level, 512));
        bytes
    }

    fn recording(level: u8) -> Recording {
        Recording::from_raw(vec![level; 512 * 2], 2, &[1]).expect("two frames of one universe")
    }

    fn first(stage: &DmxUniverses) -> Option<u8> {
        stage
            .snapshot()
            .into_iter()
            .find(|(universe, _)| *universe == 1)
            .and_then(|(_, levels)| levels.first().copied())
    }

    #[test]
    fn the_show_plays_until_a_remote_speaks_and_again_once_it_stops() {
        let mut feed = Feed::new(DmxUniverses::new(), Some(recording(7)));
        assert_eq!(feed.step(0.0, Some(0.0)), Lit::Show);
        assert_eq!(first(&feed.stage), Some(7));
        feed.heard(&frame(1, 200), 1000.0);
        assert_eq!(feed.step(1500.0, Some(0.5)), Lit::Remote);
        assert_eq!(first(&feed.stage), Some(200));
        assert_eq!(feed.step(1000.0 + REMOTE_HOLDS_MS + 1.0, Some(1.0)), Lit::Show);
        assert_eq!(first(&feed.stage), Some(7));
    }

    #[test]
    fn the_page_s_engine_wins_over_everything() {
        let mut feed = Feed::new(DmxUniverses::new(), Some(recording(7)));
        let engine = DmxUniverses::new();
        engine.write_universe(1, &[99; 512]);
        feed.engine = Some(engine);
        feed.heard(&frame(1, 200), 0.0);
        assert_eq!(feed.step(10.0, None), Lit::Engine);
        assert_eq!(first(&feed.stage), Some(99));
    }

    #[test]
    fn the_engine_s_posted_frames_win_over_a_remote_while_they_keep_coming() {
        let mut feed = Feed::new(DmxUniverses::new(), Some(recording(7)));
        feed.heard(&frame(1, 200), 0.0);
        feed.heard_engine(&frame(1, 50), 0.0);
        assert_eq!(feed.step(10.0, None), Lit::Engine);
        assert_eq!(first(&feed.stage), Some(50));
        feed.heard(&frame(1, 201), REMOTE_HOLDS_MS);
        assert_eq!(feed.step(REMOTE_HOLDS_MS + 10.0, None), Lit::Remote);
    }

    #[test]
    fn nothing_to_play_is_dark_and_a_short_message_is_ignored() {
        let mut feed = Feed::new(DmxUniverses::new(), None);
        assert_eq!(feed.step(0.0, None), Lit::Dark);
        assert_eq!(take_frames(&[1, 0, 5], &feed.remote), 0);
        assert_eq!(take_frames(&[frame(1, 1), frame(2, 2)].concat(), &feed.remote), 2);
    }
}
