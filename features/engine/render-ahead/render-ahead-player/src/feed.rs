//! What the tracks rendered ahead hand the live ones over a run of frames
//! (old Studio's `render/part.rs` `Feed` at `6985ad98f`): what reached the
//! master from them, what they summed into each live track's bus and
//! sidechain (its **lanes**), and each track's meter peaks, kept by the
//! grain so a live block's meter shows its own frames. Every buffer is
//! interleaved stereo; a track is its place in the song's order.

/// Frames a feed's meter peaks are kept by: a little under 1.5 ms at 48 kHz.
pub const PEAK_GRAIN: usize = 64;

/// The peaks of interleaved stereo `samples`, left and right.
#[must_use]
pub fn peak(samples: &[f32]) -> (f32, f32) {
    samples.as_chunks::<2>().0.iter().fold((0.0, 0.0), |(l, r), frame| {
        (f32::max(l, frame[0].abs()), f32::max(r, frame[1].abs()))
    })
}

/// One live track's share of a [`Feed`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lane {
    pub track: usize,
    pub samples: Vec<f32>,
}

/// What the tracks rendered ahead hand the live ones.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Feed {
    pub frames: usize,
    /// The live set it was rendered for ([`crate::live_print`]): a feed of
    /// one set lands on the wrong buses of another.
    pub print: u64,
    /// What reached the master from the tracks ahead (before the master's
    /// own effects and fader).
    pub master: Vec<f32>,
    /// Per live track that received from the ones ahead: its bus's sum.
    pub buses: Vec<Lane>,
    /// Per live track keyed from one ahead: its sidechain.
    pub sidechains: Vec<Lane>,
    /// Each track's post-fader peaks where the render ahead metered it.
    pub peaks: Vec<Option<(f32, f32)>>,
    /// The same every [`PEAK_GRAIN`] frames (`grains` of them a track).
    grains: usize,
    grain_peaks: Vec<(f32, f32)>,
    /// Lanes of an earlier fill, kept for their buffers.
    spare: Vec<Lane>,
}

impl Feed {
    /// Empty, for `frames` frames of the live set `print`, `tracks` long;
    /// its buffers kept, so a feed refilled allocates only as it grows.
    pub fn reset(&mut self, frames: usize, print: u64, tracks: usize) {
        self.frames = frames;
        self.print = print;
        self.master.clear();
        self.master.resize(frames * 2, 0.0);
        self.spare.append(&mut self.buses);
        self.spare.append(&mut self.sidechains);
        self.peaks.clear();
        self.peaks.resize(tracks, None);
        self.grains = frames.div_ceil(PEAK_GRAIN);
        self.grain_peaks.clear();
        self.grain_peaks.resize(tracks * self.grains, (0.0, 0.0));
    }

    /// Track `track`'s post-fader signal over the feed's frames (`post`,
    /// interleaved; empty: silence), metered: its peaks over all of them,
    /// and grain by grain.
    pub fn meter(&mut self, track: usize, post: &[f32]) {
        if let Some(slot) = self.peaks.get_mut(track) {
            *slot = Some(peak(post));
        }
        let grains = self.grains;
        let Some(cells) = self.grain_peaks.get_mut(track * grains..(track + 1) * grains) else {
            return;
        };
        for (g, cell) in cells.iter_mut().enumerate() {
            let span = g * PEAK_GRAIN * 2..((g + 1) * PEAK_GRAIN * 2).min(post.len());
            *cell = post.get(span).map_or((0.0, 0.0), peak);
        }
    }

    /// Track `track`'s peaks over frames `from..from + frames`, to the
    /// grain; `None` where it was not metered.
    fn peaks_over(&self, track: usize, from: usize, frames: usize) -> Option<(f32, f32)> {
        let whole = (*self.peaks.get(track)?)?;
        if self.grains == 0 {
            return Some(whole);
        }
        let first = track * self.grains + from / PEAK_GRAIN;
        let last = track * self.grains + (from + frames).div_ceil(PEAK_GRAIN).min(self.grains);
        let cells = self.grain_peaks.get(first..last)?;
        Some(cells.iter().fold((0.0, 0.0), |(l, r), (a, b)| (f32::max(l, *a), f32::max(r, *b))))
    }

    /// Room for `frames` frames, `lanes` lanes and `tracks` tracks' peaks
    /// without allocating: for a window filled on the real-time thread.
    pub fn reserve(&mut self, frames: usize, lanes: usize, tracks: usize) {
        self.master.reserve((frames * 2).saturating_sub(self.master.len()));
        self.buses.reserve(lanes);
        self.sidechains.reserve(lanes);
        self.spare.reserve(lanes * 2);
        self.peaks.reserve(tracks);
        while self.spare.len() < lanes * 2 {
            self.spare.push(Lane {
                track: 0,
                samples: Vec::with_capacity(frames * 2),
            });
        }
    }

    /// `samples` as track `track`'s bus (or, `sidechain`, its sidechain),
    /// in a spare lane's buffer.
    pub fn give_lane(&mut self, track: usize, samples: &[f32], sidechain: bool) {
        let mut lane = self.spare.pop().unwrap_or_default();
        lane.track = track;
        lane.samples.clear();
        lane.samples.extend_from_slice(samples);
        if sidechain {
            self.sidechains.push(lane)
        } else {
            self.buses.push(lane)
        }
    }

    /// Track `track`'s bus lane (`sidechain`: its sidechain's), if it has one.
    #[must_use]
    pub fn lane(&self, track: usize, sidechain: bool) -> Option<&[f32]> {
        let lanes = if sidechain { &self.sidechains } else { &self.buses };
        lanes.iter().find(|lane| lane.track == track).map(|lane| lane.samples.as_slice())
    }

    /// Empty, as a live block's window over the feeds rendered ahead:
    /// nothing freed, its lanes kept for the next window.
    pub fn clear_window(&mut self) {
        self.frames = 0;
        self.print = 0;
        self.master.clear();
        for lane in self.buses.iter_mut().chain(self.sidechains.iter_mut()) {
            lane.samples.clear();
        }
        self.peaks.fill(None);
    }

    /// Frames in it.
    #[must_use]
    pub const fn frames(&self) -> usize {
        self.frames
    }

    /// `src`'s frames `from..from + frames` after what it holds: a live
    /// block's window of the feeds rendered ahead, which a block can take
    /// from two of. Both of one live set.
    pub fn append(&mut self, src: &Feed, from: usize, frames: usize) {
        let span = from * 2..(from + frames) * 2;
        let at = self.frames;
        self.frames += frames;
        if let Some(samples) = src.master.get(span.clone()) {
            self.master.extend_from_slice(samples);
        }
        self.master.resize(self.frames * 2, 0.0);
        append_lanes(&mut self.buses, &mut self.spare, &src.buses, span.clone(), at, self.frames);
        append_lanes(&mut self.sidechains, &mut self.spare, &src.sidechains, span, at, self.frames);
        if self.peaks.len() < src.peaks.len() {
            self.peaks.resize(src.peaks.len(), None);
        }
        for track in 0..src.peaks.len() {
            if let Some((l, r)) = src.peaks_over(track, from, frames) {
                let (ml, mr) = self.peaks[track].get_or_insert((0.0, 0.0));
                *ml = ml.max(l);
                *mr = mr.max(r);
            }
        }
    }

    /// Frames `at..at + frames` of this one faded in over `old`'s from
    /// `from`: each frame `old · (1 − g) + this · g`, `g = gain(k)`. Linear:
    /// the two are the same song an edit apart, in phase, so a linear fade
    /// keeps the level. A lane only one side has fades against silence.
    pub fn fade_from(&mut self, at: usize, old: &Feed, from: usize, frames: usize, gain: impl Fn(usize) -> f32) {
        fade_samples(&mut self.master, at, &old.master, from, frames, &gain);
        let len = self.frames;
        fade_lanes(&mut self.buses, &mut self.spare, at, &old.buses, from, frames, len, &gain);
        fade_lanes(&mut self.sidechains, &mut self.spare, at, &old.sidechains, from, frames, len, &gain);
    }

    /// Silence for `frames` more frames: what a live block hears of the
    /// tracks ahead where nothing was ready.
    pub fn append_silence(&mut self, frames: usize) {
        self.frames += frames;
        self.master.resize(self.frames * 2, 0.0);
        for lane in self.buses.iter_mut().chain(self.sidechains.iter_mut()) {
            lane.samples.resize(self.frames * 2, 0.0);
        }
    }
}

/// Each signal's last frame in a window: what an underrun ramps down from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tail {
    pub master: [f32; 2],
    pub lanes: Vec<(usize, [f32; 2])>,
}

impl Tail {
    /// Room for `lanes` lanes, so taking one allocates nothing.
    #[must_use]
    pub fn with_room(lanes: usize) -> Tail {
        Tail {
            master: [0.0; 2],
            lanes: Vec::with_capacity(lanes),
        }
    }

    fn of(&self, track: usize) -> [f32; 2] {
        self.lanes.iter().find(|(t, _)| *t == track).map_or([0.0; 2], |(_, frame)| *frame)
    }
}

impl Feed {
    /// Its last frame of each signal into `tail` (`tail` kept when it is
    /// empty: a window with nothing in it ends where the last one did).
    pub fn tail_into(&self, tail: &mut Tail) {
        if self.frames == 0 {
            return;
        }
        let last = |samples: &[f32]| {
            let at = (self.frames - 1) * 2;
            [samples.get(at).copied().unwrap_or(0.0), samples.get(at + 1).copied().unwrap_or(0.0)]
        };
        tail.master = last(&self.master);
        tail.lanes.clear();
        for lane in &self.buses {
            if tail.lanes.len() < tail.lanes.capacity() {
                tail.lanes.push((lane.track, last(&lane.samples)));
            }
        }
    }

    /// Frames `at..` (silence: nothing was ready) given each signal's value
    /// just before them (frame `at - 1`, or `before` when `at` is 0) ramped
    /// to nothing over `len` frames: an underrun heard as a quick fade, never
    /// a step.
    pub fn ramp_out(&mut self, at: usize, len: usize, before: &Tail) {
        let len = len.max(1);
        let ramp = |samples: &mut [f32], from: [f32; 2], frames: usize| {
            for k in 0..len.min(frames.saturating_sub(at)) {
                let g = 1.0 - (k + 1) as f32 / (len + 1) as f32;
                for (c, start) in from.iter().enumerate() {
                    if let Some(s) = samples.get_mut((at + k) * 2 + c) {
                        *s = start * g;
                    }
                }
            }
        };
        let value = |samples: &[f32], fallback: [f32; 2]| {
            if at == 0 {
                fallback
            } else {
                [
                    samples.get((at - 1) * 2).copied().unwrap_or(0.0),
                    samples.get((at - 1) * 2 + 1).copied().unwrap_or(0.0),
                ]
            }
        };
        let frames = self.frames;
        let from = value(&self.master, before.master);
        ramp(&mut self.master, from, frames);
        for lane in &mut self.buses {
            let from = value(&lane.samples, before.of(lane.track));
            ramp(&mut lane.samples, from, frames);
        }
    }

    /// Frames `at..at + frames` scaled by `gain(k)`: what comes back after
    /// an underrun, faded in.
    pub fn scale(&mut self, at: usize, frames: usize, gain: impl Fn(usize) -> f32) {
        for k in 0..frames {
            let g = gain(k);
            for c in 0..2 {
                if let Some(s) = self.master.get_mut((at + k) * 2 + c) {
                    *s *= g;
                }
                for lane in &mut self.buses {
                    if let Some(s) = lane.samples.get_mut((at + k) * 2 + c) {
                        *s *= g;
                    }
                }
            }
        }
    }
}

/// A lane for `track` from `spare`'s buffers (made only if none is left),
/// empty.
fn lane_for(spare: &mut Vec<Lane>, track: usize) -> Lane {
    let mut lane = spare.pop().unwrap_or_default();
    lane.track = track;
    lane.samples.clear();
    lane
}

/// `src`'s lanes' `span` added after frame `at` of `dst`'s, which end at
/// `frames`: a lane only one side has is silence on the other.
fn append_lanes(dst: &mut Vec<Lane>, spare: &mut Vec<Lane>, src: &[Lane], span: std::ops::Range<usize>, at: usize, frames: usize) {
    for lane in src {
        let slot = if let Some(i) = dst.iter().position(|l| l.track == lane.track) {
            i
        } else {
            dst.push(lane_for(spare, lane.track));
            dst.len() - 1
        };
        let samples = &mut dst[slot].samples;
        samples.resize(at * 2, 0.0);
        if let Some(s) = lane.samples.get(span.clone()) {
            samples.extend_from_slice(s);
        }
    }
    for lane in dst.iter_mut() {
        lane.samples.resize(frames * 2, 0.0);
    }
}

/// `new`'s frames `at..at + frames` faded in over `old`'s from `from`
/// (`old` silence where it is short).
fn fade_samples(new: &mut [f32], at: usize, old: &[f32], from: usize, frames: usize, gain: &impl Fn(usize) -> f32) {
    for k in 0..frames {
        let g = gain(k);
        for c in 0..2 {
            let o = old.get((from + k) * 2 + c).copied().unwrap_or(0.0);
            if let Some(n) = new.get_mut((at + k) * 2 + c) {
                *n = o * (1.0 - g) + *n * g;
            }
        }
    }
}

/// [`fade_samples`] lane by lane, matched by track: a lane `old` has and
/// `new` hasn't is added (`new` silent there), `len` frames long.
#[allow(clippy::too_many_arguments)]
fn fade_lanes(
    new: &mut Vec<Lane>,
    spare: &mut Vec<Lane>,
    at: usize,
    old: &[Lane],
    from: usize,
    frames: usize,
    len: usize,
    gain: &impl Fn(usize) -> f32,
) {
    for lane in new.iter_mut() {
        let theirs = old.iter().find(|o| o.track == lane.track).map_or(&[][..], |o| o.samples.as_slice());
        fade_samples(&mut lane.samples, at, theirs, from, frames, gain);
    }
    for lane in old {
        if new.iter().any(|n| n.track == lane.track) {
            continue;
        }
        let mut faded = lane_for(spare, lane.track);
        faded.samples.resize(len * 2, 0.0);
        fade_samples(&mut faded.samples, at, &lane.samples, from, frames, gain);
        new.push(faded);
    }
}
