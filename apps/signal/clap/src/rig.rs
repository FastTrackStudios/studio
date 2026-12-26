//! Signal's rig in the plug-in: the patches it plays the sampler through
//! (`signal::Patches`, each a chain of Signal's blocks), every one built
//! off the audio thread, one playing.
//!
//! - **Switching.** A program change selects patch N (the timeline's, at
//!   its frame; a live one at once). The patch left fades out under the new
//!   one over [`signal::FADE_MS`], both running, so nothing clicks; the fade
//!   waits for the new one to be heard (the rig's latency). A patch
//!   not playing stands still, so one come back to starts clear: its delays
//!   and reverbs would otherwise sound what was played before it was left.
//! - **Seeks.** At a discontinuity the patch is the one the timeline had
//!   switched to by then, with no fade ([`Rig::jump_to`]): from any start,
//!   the same patch on the same frame. A block with memory (a delay, a
//!   reverb) starts empty there, so a start inside its tail differs from a
//!   play-through until its memory has passed (an open item of the
//!   determinism contract: the sampler's own voices are rebuilt exactly).
//! - **Real time.** [`Rig::process`] works in place on the plug-in's two
//!   channels; it allocates nothing (its fade buffers are made with it).

use std::path::Path;

use signal::{Chain, Patches};
use signal_dsp::graph::{self, BuildOptions};
use signal_dsp::host::{HostError, SignalHost};
use signal_dsp::{BlockFactory, BuiltinFactory, Processor};

/// Reads a block's files (a NAM capture, a cabinet IR) from the disk.
struct Files;

impl SignalHost for Files {
    fn load_file(&self, asset: &signal::AssetRef) -> Result<Vec<u8>, HostError> {
        std::fs::read(&asset.path).map_err(|e| HostError::NotFound(format!("{}: {e}", asset.path)))
    }
}

/// A patch, held back so that every patch of the rig is as late as the
/// latest: a switch doesn't move the part in time, and the host is told one
/// latency.
struct Line {
    processor: Processor,
    /// The frames it's held back by, round and round.
    wait: Vec<[f32; 2]>,
    at: usize,
}

impl Line {
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        self.processor
            .process(&mut [&mut left[..frames], &mut right[..frames]], 2, frames, &[], &[]);
        if self.wait.is_empty() {
            return;
        }
        for (left, right) in left.iter_mut().zip(right) {
            [*left, *right] = std::mem::replace(&mut self.wait[self.at], [*left, *right]);
            self.at = (self.at + 1) % self.wait.len();
        }
    }

    fn reset(&mut self) {
        self.processor.reset();
        self.wait.fill([0.0; 2]);
    }
}

/// The patches, one playing, and the one fading out under it.
pub struct Rig {
    patches: Vec<(String, Line)>,
    /// How many frames late it plays, whichever patch does.
    latency: u32,
    /// The patch it opens on: what plays before the timeline's first switch.
    opening: usize,
    playing: usize,
    /// `(patch, frames left till it's silent)`: more than the fade while the
    /// patch come to hasn't sounded yet (the rig's latency).
    leaving: Option<(usize, usize)>,
    /// A switch to come: `(frames till then, patch)`.
    coming: Option<(usize, usize)>,
    fade: usize,
    /// The leaving patch's own copy of the input, each channel.
    held: [Vec<f32>; 2],
}

/// The patches in the rig file at `path`.
///
/// # Errors
///
/// When the file doesn't read or holds neither patches nor a chain.
pub fn patches_in(path: &Path) -> Result<Patches, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    patches_of(&text)
}

/// What a rig file holds: patches, or one chain.
fn patches_of(text: &str) -> Result<Patches, String> {
    if let Ok(patches) = serde_json::from_str::<Patches>(text) {
        return Ok(patches);
    }
    let chain: Chain = serde_json::from_str(text).map_err(|e| format!("neither patches nor a chain: {e}"))?;
    let name = chain.name.clone();
    Ok(Patches {
        patches: vec![(name.clone(), chain)],
        playing: name,
    })
}

impl Rig {
    /// The rig in the file at `path` (`signal::Patches` or one
    /// `signal::Chain`, JSON), built at `rate` for blocks of at most
    /// `max_block`.
    ///
    /// # Errors
    ///
    /// When the file doesn't read, or holds no patches.
    pub fn open(path: &Path, rate: f32, max_block: usize) -> Result<Rig, String> {
        Rig::build(&patches_in(path)?, rate, max_block)
    }

    /// `patches`, built. A block that can't run here (a capture's file
    /// missing) is passed by, as in Signal: the rest of the rig plays.
    ///
    /// # Errors
    ///
    /// When there are no patches.
    pub fn build(patches: &Patches, rate: f32, max_block: usize) -> Result<Rig, String> {
        let factories: [&dyn BlockFactory; 1] = [&BuiltinFactory];
        let options = BuildOptions {
            sample_rate: rate,
            max_block: max_block.min(signal_dsp::MAX_BLOCK),
            port: None,
            factories: &factories,
            host: &Files,
        };
        let mut built = Vec::with_capacity(patches.patches.len());
        for (name, chain) in &patches.patches {
            let (graph, report) = graph::build(chain, &options);
            if !report.all_active() {
                tracing::warn!(patch = %name, blocks = ?report.blocks, "a block can't run here: passed by");
            }
            let late = graph.latency();
            let mut processor = Processor::new();
            // A new processor has no graph to give back.
            let _ = processor.install(graph);
            built.push((name.clone(), processor, late));
        }
        if built.is_empty() {
            return Err("a rig with no patches".into());
        }
        let fade = ((signal::FADE_MS * f64::from(rate) / 1000.0).round() as usize).max(1);
        let latency = built.iter().map(|(_, _, late)| *late).max().unwrap_or(0);
        let opening = patches.place(&patches.playing).unwrap_or(0);
        Ok(Rig {
            opening,
            playing: opening,
            patches: built
                .into_iter()
                .map(|(name, processor, late)| {
                    let wait = vec![[0.0; 2]; (latency - late) as usize];
                    (name, Line { processor, wait, at: 0 })
                })
                .collect(),
            latency,
            leaving: None,
            coming: None,
            fade,
            held: [vec![0.0; max_block.max(1)], vec![0.0; max_block.max(1)]],
        })
    }

    /// How many patches.
    #[must_use]
    pub fn len(&self) -> usize {
        self.patches.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.patches.is_empty()
    }

    /// The patches' names, in order.
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        self.patches.iter().map(|(name, _)| name.clone()).collect()
    }

    /// How many frames late it plays: the latest patch's own latency, which
    /// the others wait for.
    #[must_use]
    pub fn latency(&self) -> u32 {
        self.latency
    }

    /// Which patch plays.
    #[must_use]
    pub fn playing(&self) -> usize {
        self.playing
    }

    /// The patch a program change selects: program N is patch N, the last
    /// one past the end.
    #[must_use]
    pub fn patch_of_program(&self, program: u8) -> usize {
        usize::from(program).min(self.patches.len().saturating_sub(1))
    }

    /// Switch to `patch` with a fade (a program change as it plays).
    pub fn switch(&mut self, patch: usize) {
        let patch = patch.min(self.patches.len() - 1);
        if patch == self.playing {
            return;
        }
        let whole = self.latency as usize + self.fade;
        self.leaving = match self.leaving {
            // The one come to hasn't sounded yet: the one left plays on, or
            // goes to the new one instead.
            Some((leaving, left)) if left > self.fade => (leaving != patch).then(|| {
                self.patches[patch].1.reset();
                (leaving, whole)
            }),
            // Back before it had faded out: it rises from where it was.
            Some((leaving, left)) if leaving == patch => Some((self.playing, self.fade.saturating_sub(left).max(1))),
            _ => {
                self.patches[patch].1.reset();
                Some((self.playing, whole))
            }
        };
        self.playing = patch;
    }

    /// Switch to `patch`, `frames` into what's played next (a pedal's program
    /// change on its own frame).
    pub fn switch_in(&mut self, frames: usize, patch: usize) {
        self.coming = Some((frames, patch));
    }

    /// The patch it opens on: before the timeline's first switch.
    #[must_use]
    pub fn opening(&self) -> usize {
        self.opening
    }

    /// Open on `patch` from now on: it plays before the timeline's first
    /// switch.
    pub fn open_on(&mut self, patch: usize) {
        self.opening = patch.min(self.patches.len() - 1);
    }

    /// The player's own choice (the window's click, a pedal while stopped):
    /// it plays now, and it's the patch a start opens on.
    pub fn choose(&mut self, patch: usize) {
        self.open_on(patch);
        self.switch(patch);
    }

    /// Switch to `patch` at once, no fade (a seek: where a play-through
    /// would be).
    pub fn jump_to(&mut self, patch: usize) {
        let patch = patch.min(self.patches.len() - 1);
        if patch != self.playing {
            self.patches[patch].1.reset();
        }
        self.playing = patch;
        self.leaving = None;
        self.coming = None;
    }

    /// Run the rig over `left` and `right` in place (one stretch of at most
    /// the rig's longest block).
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        let mut from = 0;
        match self.coming {
            Some((wait, patch)) if wait < frames => {
                self.coming = None;
                if wait > 0 {
                    self.stretch(&mut left[..wait], &mut right[..wait]);
                }
                self.switch(patch);
                from = wait;
            }
            Some((wait, patch)) => self.coming = Some((wait - frames, patch)),
            None => {}
        }
        self.stretch(&mut left[from..frames], &mut right[from..frames]);
    }

    fn stretch(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        let Some((leaving, left_frames)) = self.leaving else {
            self.patches[self.playing].1.process(&mut left[..frames], &mut right[..frames]);
            return;
        };
        // The leaving patch runs on its own copy of the input, whole till the
        // new one is heard, and then fades out linearly under it.
        let [held_left, held_right] = &mut self.held;
        let frames = frames.min(held_left.len());
        held_left[..frames].copy_from_slice(&left[..frames]);
        held_right[..frames].copy_from_slice(&right[..frames]);
        self.patches[leaving].1.process(&mut held_left[..frames], &mut held_right[..frames]);
        self.patches[self.playing].1.process(&mut left[..frames], &mut right[..frames]);
        for i in 0..frames {
            let out = ((left_frames as f32 - i as f32) / self.fade as f32).clamp(0.0, 1.0);
            let into = 1.0 - out;
            left[i] = left[i] * into + held_left[i] * out;
            right[i] = right[i] * into + held_right[i] * out;
        }
        self.leaving = left_frames.checked_sub(frames).filter(|left| *left > 0).map(|left| (leaving, left));
    }
}

impl Rig {
    /// Where a play-through from the top would be at `pos`: the patch the
    /// timeline had switched to by then, else the one it opens on; no fade.
    pub fn place_at(&mut self, pos: i64, switches: &[(i64, u8)]) {
        let patch = program_at(switches, pos).map_or(self.opening, |program| self.patch_of_program(program));
        self.jump_to(patch);
    }

    /// Play the stretch of the timeline from `pos` over `left` and `right`,
    /// each of the timeline's switches inside it on its frame. The plug-in
    /// plays through this and so does a replay ([`crate::replay`]): the same
    /// arithmetic, so the same samples.
    pub fn play(&mut self, left: &mut [f32], right: &mut [f32], pos: i64, switches: &[(i64, u8)]) {
        let frames = left.len().min(right.len());
        let end = pos + frames as i64;
        let first = switches.partition_point(|(at, _)| *at <= pos);
        let mut from = 0usize;
        for &(at, program) in switches[first..].iter().take_while(|(at, _)| *at < end) {
            let to = (at - pos) as usize;
            self.process(&mut left[from..to], &mut right[from..to]);
            self.switch(self.patch_of_program(program));
            from = to;
        }
        self.process(&mut left[from..frames], &mut right[from..frames]);
    }
}

/// Where the timeline switches patch: `(frame, program)`, by frame.
pub type Switches = Vec<(i64, u8)>;

/// The program the timeline had selected by `frame`: the last switch at or
/// before it.
#[must_use]
pub fn program_at(switches: &[(i64, u8)], frame: i64) -> Option<u8> {
    let i = switches.partition_point(|(at, _)| *at <= frame);
    i.checked_sub(1).map(|i| switches[i].1)
}
