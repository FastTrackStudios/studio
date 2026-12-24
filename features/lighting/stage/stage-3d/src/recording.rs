//! What was on the wire, recorded: frames at a steady rate, played on a
//! loop into the stage's DMX while nothing live arrives. The phone's Lights
//! tab lights its stage with the desktop engine's sACN when it's sent to
//! the phone, and with a recording until then.
//!
//! A recording is the goldens' form (`lighting-data`'s
//! `data/goldens/*.frames.zz`): zlib of the raw frames, each frame every
//! universe's 512 bytes in turn.

use std::io::Read as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::DmxUniverses;
use crate::dmx::UNIVERSE_LEN;

/// Frames at a steady rate, for some universes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recording {
    hz: u32,
    universes: Vec<u16>,
    raw: Vec<u8>,
}

impl Recording {
    /// `raw` frames at `hz` a second, each `universes`' 512 bytes in turn.
    ///
    /// # Errors
    ///
    /// No universes, a rate of zero, or bytes that aren't whole frames (the
    /// words).
    pub fn from_raw(raw: Vec<u8>, hz: u32, universes: &[u16]) -> Result<Recording, String> {
        let frame = UNIVERSE_LEN * universes.len();
        if frame == 0 || hz == 0 {
            return Err("a recording needs a universe and a rate".to_owned());
        }
        if raw.is_empty() || !raw.len().is_multiple_of(frame) {
            return Err(format!("{} bytes aren't whole frames of {frame}", raw.len()));
        }
        Ok(Recording {
            hz,
            universes: universes.to_vec(),
            raw,
        })
    }

    /// A recording packed with zlib, as the goldens are.
    ///
    /// # Errors
    ///
    /// It doesn't inflate, or [`Recording::from_raw`]'s.
    pub fn from_packed(packed: &[u8], hz: u32, universes: &[u16]) -> Result<Recording, String> {
        let mut raw = Vec::new();
        flate2::read::ZlibDecoder::new(packed)
            .read_to_end(&mut raw)
            .map_err(|why| format!("the recording doesn't inflate: {why}"))?;
        Recording::from_raw(raw, hz, universes)
    }

    /// How many frames.
    #[must_use]
    pub fn frames(&self) -> usize {
        self.raw.len() / (UNIVERSE_LEN * self.universes.len())
    }

    /// The frame `elapsed` into playing it, from the top again at its end.
    #[must_use]
    pub fn frame_at(&self, elapsed: Duration) -> usize {
        let n = elapsed.as_nanos() * u128::from(self.hz) / 1_000_000_000;
        usize::try_from(n % self.frames().max(1) as u128).unwrap_or(0)
    }

    /// Frame `k`'s levels, by universe.
    #[expect(clippy::chunks_exact_to_as_chunks, reason = "each universe is handed out as a slice")]
    pub fn levels(&self, k: usize) -> impl Iterator<Item = (u16, &[u8])> {
        let frame = UNIVERSE_LEN * self.universes.len();
        let bytes = self.raw.get(k * frame..(k + 1) * frame).unwrap_or_default();
        self.universes.iter().copied().zip(bytes.chunks_exact(UNIVERSE_LEN))
    }
}

/// Where the lights come from now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lights {
    /// A look held by hand (a free session: nothing synced), over
    /// everything else.
    Held,
    /// What arrives on the wire: once anything has, it's all that's shown.
    Live,
    /// The recording, until something arrives.
    Recorded,
    /// Nothing yet, and nothing recorded: the stage dark.
    Dark,
}

/// Which lights to show: a held look over all; the wire's once it has
/// said anything; else the recording if there is one.
#[must_use]
pub fn lights(held: bool, live_seen: bool, recorded: bool) -> Lights {
    match (held, live_seen, recorded) {
        (true, _, _) => Lights::Held,
        (false, true, _) => Lights::Live,
        (false, false, true) => Lights::Recorded,
        (false, false, false) => Lights::Dark,
    }
}

/// A held look's bytes, set and cleared by the app (a free session's), read
/// by [`play`] each tick.
pub type Held = Arc<std::sync::Mutex<Option<Vec<(u16, u16, u8)>>>>;

/// A held look's bytes as whole frames, by universe: every other byte 0.
#[must_use]
pub fn held_frames(bytes: &[(u16, u16, u8)]) -> std::collections::BTreeMap<u16, [u8; UNIVERSE_LEN]> {
    let mut frames = std::collections::BTreeMap::new();
    for (universe, channel, level) in bytes {
        let frame = frames.entry(*universe).or_insert([0; UNIVERSE_LEN]);
        if let Some(byte) = frame.get_mut(usize::from(*channel)) {
            *byte = *level;
        }
    }
    frames
}

/// Plays `recording` into `stage` at its rate while `live` (what the wire
/// writes) has had nothing, and `live`'s frames once it has, unless a look
/// is `held`; until `stop`. What it shows now is in `showing`.
pub fn play(
    stage: DmxUniverses,
    live: DmxUniverses,
    recording: Option<Recording>,
    held: Held,
    stop: Arc<AtomicBool>,
    showing: Arc<std::sync::Mutex<Lights>>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let began = Instant::now();
        let tick = Duration::from_secs(1) / recording.as_ref().map_or(40, |recording| recording.hz);
        while !stop.load(Ordering::Relaxed) {
            let heard = live.snapshot();
            let look = held.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let now = lights(look.is_some(), !heard.is_empty(), recording.is_some());
            match (now, &recording) {
                (Lights::Held, _) => {
                    // Only the look: each universe it touches written whole, once.
                    for (universe, levels) in held_frames(look.as_deref().unwrap_or_default()) {
                        stage.write_universe(universe, &levels);
                    }
                }
                (Lights::Live, _) => {
                    for (universe, levels) in &heard {
                        stage.write_universe(*universe, levels);
                    }
                }
                (Lights::Recorded, Some(recording)) => {
                    for (universe, levels) in recording.levels(recording.frame_at(began.elapsed())) {
                        stage.write_universe(universe, levels);
                    }
                }
                (Lights::Recorded | Lights::Dark, _) => {}
            }
            *showing.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = now;
            std::thread::sleep(tick);
        }
    })
}
