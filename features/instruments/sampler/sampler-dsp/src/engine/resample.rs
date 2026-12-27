//! Kontakt 8.7.1's sample-playback resampler, ported from KONTRA
//! (FastTrackStudios/kontra, `crates/engine/voice/src/resample.rs` @
//! 09ccf3c7b, 46eab28de; Apache-2.0, © DerpcatMusic and contributors):
//! which path plays a block (a plain copy, the Normal quality's 4-point
//! Lagrange, or the High and Ultra qualities' windowed sincs), and the f32
//! cursor it keeps. Changed: the sinc reads one output frame at a time from
//! a caller's window.
//!
//! Addresses are in the macOS arm64 `Kontakt 8` binary (8.7.1).
//!
//! - `BDsp::GetBlockSampler` (0x45f768) forms the block's step once, in
//!   f32; `BDsp::DoGetBlockSampler` (0x46238c) copies frames when
//!   `|step - 1| <= 1e-4` (no interpolation, the fraction left alone).
//! - `BSample::FillBlock_ResL` (0x462a80) reads through 512-frame cache
//!   buffers aligned on 512 source frames (`BSample::CachePCM`, 0x4cde70).
//!   While frames `pos - 1 ..= pos + 2` sit in one buffer and no loop folds
//!   them, `ResampleChannelQuad_L_SSE2` (0x4cf1b4) runs with the cursor as
//!   one f32 *relative to the buffer* (`p = (float)rel + frac`), `p += step`
//!   per frame: a scalar prologue up to the output's 16-byte alignment, then
//!   four lanes `p, p+s, p+2s, p+3s` each stepping by `4s`, then a scalar
//!   tail. Elsewhere (a buffer seam, a loop's fold) one frame at a time,
//!   with `p = frac + 1`.
//!
//! The cursor is in *logical* frames (frames played, a loop unrolled);
//! [`Layout::map`] folds one onto the sample. Everything here is plain
//! arithmetic on caller-owned buffers: no allocation, no I/O.

/// How a voice reads its sample between frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Interp {
    /// Linear interpolation on an f64 cursor (the engine's own).
    #[default]
    Linear,
    /// Four-point Hermite interpolation on the native cursor.
    Hermite,
    /// Kontakt's Normal quality (`FillBlock_ResL`): the block-formed f32
    /// step, the cache-relative f32 cursor and the 4-point Lagrange.
    KontaktNormal,
    /// Kontakt's High quality: the 9-tap Kaiser-windowed sinc
    /// (`FillBlock_ResWS`, `BWindowedSincTable<9, 128>`).
    KontaktHigh,
    /// Kontakt's Ultra quality: the 25-tap windowed sinc.
    KontaktUltra,
}

impl Interp {
    /// A spec's `interpolation`: `"hermite"`, `"kontakt_normal"` (or `"kontakt"`),
    /// `"kontakt_high"`, `"kontakt_ultra"`; anything else (`""`, `"linear"`)
    /// is [`Interp::Linear`].
    #[must_use]
    pub fn parse(s: &str) -> Self {
        match s.trim() {
            "hermite" => Self::Hermite,
            "kontakt_normal" | "kontakt" => Self::KontaktNormal,
            "kontakt_high" => Self::KontaktHigh,
            "kontakt_ultra" => Self::KontaktUltra,
            _ => Self::Linear,
        }
    }

    /// Played through Kontakt's resampler.
    #[must_use]
    pub fn is_kontakt(self) -> bool {
        matches!(self, Self::KontaktNormal | Self::KontaktHigh | Self::KontaktUltra)
    }

    /// A windowed sinc (High or Ultra).
    #[must_use]
    pub fn is_sinc(self) -> bool {
        matches!(self, Self::KontaktHigh | Self::KontaktUltra)
    }
}

/// The host block Kontakt forms its step and plans its reads over, frames,
/// on the engine's absolute frame grid: 128, the block KONTRA's `play` (the
/// null reference) and `render_css_live` render in.
pub const KONTAKT_BLOCK: usize = 128;

/// `DoGetBlockSampler`'s test: within this of 1 the block is copied.
const BYPASS: f32 = 1.0e-4;
/// `CachePCM`'s buffer, source frames.
const CACHE: i64 = 512;
/// The kernel's highest relative frame: `pos + 2` stays in the buffer.
const CACHE_LIMIT: i64 = 510;

/// Kontakt's `BFractionalPos`, in logical frames.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Cursor {
    pub pos: i64,
    pub frac: f32,
}

/// One output frame's read: the logical frame it is at and the fraction past
/// it, in the f32 Kontakt holds it in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Tap {
    pub at: i64,
    pub frac: f32,
}

/// One block of planned reads.
pub(crate) type Plan = [Tap; KONTAKT_BLOCK];

/// What a voice plays, in sample frames: from `start` to `end`, through a
/// forward loop `[ls, le)` taken if the cursor started before its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    pub start: i64,
    pub end: i64,
    pub looped: Option<(i64, i64)>,
}

impl Layout {
    /// The sample frame logical frame `l` plays.
    #[inline]
    #[must_use]
    pub fn map(&self, l: i64) -> i64 {
        match self.looped {
            Some((ls, le)) if l >= le => ls + (l - le) % (le - ls),
            _ => l,
        }
    }

    /// The sample frame logical `l` plays, if any: silence before the start
    /// and past the end.
    #[inline]
    #[must_use]
    pub fn frame(&self, l: i64) -> Option<usize> {
        if l < self.start {
            return None;
        }
        let f = self.map(l);
        (f < self.end).then_some(f as usize)
    }

    /// The forward run holding logical `l`: its sample frame and the frame
    /// the run ends before (the loop's end, or the region's).
    fn run(&self, l: i64) -> Option<(i64, i64)> {
        if l < self.start {
            return None;
        }
        let f = self.map(l);
        let end = self.looped.map_or(self.end, |(_, le)| le);
        (f < end).then_some((f, end))
    }
}

/// Fills `out` with one Kontakt block's reads (one `GetBlockSampler` call,
/// its output buffer aligned at `out[0]`) at `step`, moving `cur`. Returns
/// `true` for a block copied whole (each read is its frame, the fraction
/// ignored).
pub(crate) fn block(layout: &Layout, cur: &mut Cursor, step: f32, out: &mut [Tap]) -> bool {
    if (step + -1.0).abs() <= BYPASS {
        copy_block(cur, out);
        return true;
    }
    resl_by(layout, cur, step, out, 0, None, Kernel::Quad);
    false
}

/// [`block`] for the first block of a voice whose group modulates pitch:
/// Kontakt's `ProcessVoice` (0x45aad0) reads it through
/// `ResampleChannelQuad_L_mod_SSE2` (0x4cf538), whose cursor steps one
/// frame at a time, `p += s·1.0`, instead of four lanes stepping by `4s`;
/// the sub-frame offset that leaves holds for the voice's life.
///
/// Ported from KONTRA (FastTrackStudios/kontra,
/// `crates/engine/voice/src/resample.rs` `quad_mod` @ b9ea9e629, narrowed
/// to pitch-modulated groups by a74d1f681; Apache-2.0, © DerpcatMusic and
/// contributors). CSSS Violin I shorts −75.7 → −103.9 dB, Damage Ethnic
/// Ens −76.9 → −86.9 dB.
pub(crate) fn block_serial(layout: &Layout, cur: &mut Cursor, step: f32, out: &mut [Tap]) -> bool {
    if (step + -1.0).abs() <= BYPASS {
        copy_block(cur, out);
        return true;
    }
    resl_by(layout, cur, step, out, 0, None, Kernel::Serial);
    false
}

/// Which kernel a cache window's run reads through.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kernel {
    /// `ResampleChannelQuad_L_SSE2`: four lanes stepping by `4s`.
    Quad,
    /// `ResampleChannelQuad_L_mod_SSE2`: one frame at a time.
    Serial,
}

/// [`block`] at High or Ultra quality: `BFractionalPos` steps the cursor by
/// `step` a frame (`pos += trunc(step + frac)`), each read a sinc.
pub(crate) fn sinc_block(cur: &mut Cursor, step: f32, out: &mut [Tap]) -> bool {
    if (step + -1.0).abs() <= BYPASS {
        copy_block(cur, out);
        return true;
    }
    for tap in out {
        *tap = Tap {
            at: cur.pos,
            frac: cur.frac,
        };
        let t = step + cur.frac;
        let i = t as i32;
        cur.pos += i64::from(i);
        cur.frac = t - i as f32;
    }
    false
}

/// A block copied whole: each read its frame, the fraction left alone.
fn copy_block(cur: &mut Cursor, out: &mut [Tap]) {
    for tap in out {
        *tap = Tap {
            at: cur.pos,
            frac: cur.frac,
        };
        cur.pos += 1;
    }
}

/// Where the 4-at-a-time kernel may run from logical `pos`: the logical
/// position of its cache buffer's first frame and the kernel's limit (the
/// relative frame it stops before). `None`: frame `pos - 1` is not in a
/// forward run with `pos + 2`.
fn cache_window(layout: &Layout, pos: i64) -> Option<(i64, i64)> {
    let (first, end) = layout.run(pos - 1)?;
    let buffer = first - first.rem_euclid(CACHE);
    let rel = first + 1 - buffer;
    let last = end - 1;
    let limit = CACHE_LIMIT.min(last - 1 - buffer);
    Some((pos - rel, limit))
}

/// One `FillBlock_ResL` call over `out[o..]` (the output buffer aligned at
/// `out[0]`), up to its end position `end` when it has one (its `param_8`:
/// the kernel's limit is at most `end` less the cache buffer's first frame,
/// and it reads while the cursor is before `end`); returns the next output
/// index. Time Machine II reads its grains through it ([`super::tm2`]).
pub(crate) fn resl(layout: &Layout, cur: &mut Cursor, step: f32, out: &mut [Tap], o: usize, end: Option<i64>) -> usize {
    resl_by(layout, cur, step, out, o, end, Kernel::Quad)
}

/// [`resl`] through `kernel`.
fn resl_by(layout: &Layout, cur: &mut Cursor, step: f32, out: &mut [Tap], mut o: usize, end: Option<i64>, kernel: Kernel) -> usize {
    let n = out.len();
    while o < n && end.is_none_or(|e| cur.pos < e) {
        if let Some((base, limit)) = cache_window(layout, cur.pos).map(|(base, limit)| (base, end.map_or(limit, |e| limit.min(e - base))))
            && cur.pos - base < limit
        {
            let mut rel = (cur.pos - base) as i32;
            let before = o;
            o = match kernel {
                Kernel::Quad => quad(base, &mut rel, &mut cur.frac, step, limit as i32, out, o),
                Kernel::Serial => serial(base, &mut rel, &mut cur.frac, step, limit as i32, out, o),
            };
            cur.pos = base + i64::from(rel);
            if o > before {
                continue;
            }
        }
        // One source frame at a time (a cache seam or a loop's fold).
        let mut p = cur.frac + 1.0;
        let mut i = 1i32;
        loop {
            if let Some(tap) = out.get_mut(o) {
                *tap = Tap {
                    at: cur.pos,
                    frac: p - i as f32,
                };
            }
            p += step;
            i = p as i32;
            let left = n - o;
            o += 1;
            if left < 2 || i >= 2 {
                break;
            }
        }
        cur.frac = p - i as f32;
        cur.pos += i64::from(i - 1);
    }
    o
}

/// `ResampleChannelQuad_L_mod_SSE2` (0x4cf538) with every frame's pitch
/// factor 1.0: the cursor steps one frame at a time, `p = p + s·1.0`
/// (0x4cf6d0..0x4cf7f4), until the relative frame reaches `limit`; returns
/// the next output index.
fn serial(base: i64, rel: &mut i32, frac: &mut f32, s: f32, limit: i32, out: &mut [Tap], mut o: usize) -> usize {
    let mut p = *frac + *rel as f32;
    let mut i = *rel;
    while o < out.len() && i < limit {
        if let Some(tap) = out.get_mut(o) {
            *tap = Tap {
                at: base + i64::from(i),
                frac: p - i as f32,
            };
        }
        o += 1;
        p += s * 1.0;
        i = p as i32;
    }
    *frac = p - i as f32;
    *rel = i;
    o
}

/// `ResampleChannelQuad_L_SSE2` from output `o` on: reads into `out` while
/// the relative frame stays below `limit`; returns the next output index.
/// The output buffer is 16-byte aligned at `out[0]`.
fn quad(base: i64, rel: &mut i32, frac: &mut f32, s: f32, limit: i32, out: &mut [Tap], mut o: usize) -> usize {
    let mut count = out.len() - o;
    let mut emit = |o: &mut usize, i: i32, fr: f32| {
        if let Some(tap) = out.get_mut(*o) {
            *tap = Tap {
                at: base + i64::from(i),
                frac: fr,
            };
        }
        *o += 1;
    };
    // Scalar up to the output's alignment.
    let k = ((4 - o % 4) % 4).min(count);
    let mut p = *frac + *rel as f32;
    let mut i = *rel;
    if k >= 1 && i < limit {
        let mut left = k;
        loop {
            emit(&mut o, i, p - i as f32);
            p += s;
            i = p as i32;
            let was = left;
            left -= 1;
            if was < 2 || i >= limit {
                break;
            }
        }
        count -= k - left;
    } else {
        i = p as i32;
    }
    *frac = p - i as f32;
    *rel = i;
    if count < 1 {
        return o;
    }
    // Four lanes, each stepping by 4s.
    p = *frac + *rel as f32;
    let l1 = p + s;
    let l2 = l1 + s;
    let mut lanes = [p, l1, l2, l2 + s];
    if count >= 4 {
        let s4 = s * 4.0;
        loop {
            if lanes[3] as i32 >= limit {
                break;
            }
            for lane in &mut lanes {
                let i = *lane as i32;
                emit(&mut o, i, *lane - i as f32);
                *lane += s4;
            }
            let was = count;
            count -= 4;
            if was <= 7 {
                break;
            }
        }
    }
    i = lanes[0] as i32;
    *frac = lanes[0] - i as f32;
    *rel = i;
    if i >= limit || count < 1 {
        return o;
    }
    // The scalar tail.
    p = *frac + i as f32;
    loop {
        emit(&mut o, i, p - i as f32);
        p += s;
        i = p as i32;
        let was = count;
        count -= 1;
        if was < 2 || i >= limit {
            break;
        }
    }
    *frac = p - i as f32;
    *rel = i;
    o
}

/// Normal quality's 4-point Lagrange between `y1` and `y2`, at `frac` past
/// `y1`, in Kontakt's order of operations (no fused multiply-adds).
#[inline]
#[must_use]
pub fn lagrange(frac: f32, y0: f32, y1: f32, y2: f32, y3: f32) -> f32 {
    let d = frac + 1.0;
    let d1 = d + -1.0;
    let d2 = d1 + -1.0;
    let d3 = d2 + -1.0;
    let half = d3 * ((d * y1) * d2 - (d * y2) * d1) * 0.5;
    let sixth = (((d * y3) * d1) * d2 - ((y0 * d1) * d2) * d3) * SIXTH;
    half + sixth
}

/// `0x3e2aaaab`.
const SIXTH: f32 = 0.166_666_67;

/// Phases per tap of the sinc tables.
pub const PHASES: usize = 128;

/// Most frames a sinc read reaches on either side of its frame; a read that
/// would reach further (Ultra above about 5× pitch) plays the Lagrange.
pub const SINC_REACH: usize = 48;

/// One `BWindowedSincTable<taps, 128>`: the kernel's right half sampled at
/// 128 phases per tap, `t[k]` and its slope `d[k] = t[k + 1] − t[k]`.
pub struct SincTable {
    pub t: Box<[f32]>,
    pub d: Box<[f32]>,
}

impl SincTable {
    /// `BWindowedSincTable(fc, beta)` (0x25775c for 25 taps): the sinc in f64
    /// rounded to f32, times a Kaiser window rounded to f32.
    #[must_use]
    pub fn new(taps: usize, fc: f32, beta: f32) -> Self {
        let m = (taps - 1) / 2 * PHASES;
        let fc_d = f64::from(fc);
        let mut t = vec![0.0f32; m + 1];
        t[0] = fc;
        for (k, v) in t.iter_mut().enumerate().skip(1) {
            let u = (k as f64 * (1.0 / PHASES as f64)) * std::f64::consts::PI;
            *v = ((u * fc_d).sin() / u) as f32;
        }
        let beta_d = f64::from(beta);
        let norm = 1.0 / bessel_i0(beta_d * 0.5);
        let step = 1.0 / m as f64;
        for (k, v) in t.iter_mut().enumerate().skip(1) {
            let x = k as f64 * step;
            let a = (-x).mul_add(x, 1.0).max(0.0).sqrt() * beta_d * 0.5;
            *v *= (norm * bessel_i0(a)) as f32;
        }
        let mut d = vec![0.0f32; m + 1];
        for k in 0..m {
            d[k] = t[k + 1] - t[k];
        }
        Self {
            t: t.into_boxed_slice(),
            d: d.into_boxed_slice(),
        }
    }

    /// Phases in the half kernel (`M`).
    #[must_use]
    pub fn len(&self) -> usize {
        self.t.len() - 1
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The modified Bessel function of order 0 as Kontakt sums it, of `2z`:
/// `1 + Σ term`, `term *= (z/n)²` while the term is at least 1e-21.
fn bessel_i0(z: f64) -> f64 {
    let eps = f64::from_bits(0x3b92_e3b4_0a0e_9b4f);
    let (mut sum, mut term) = (1.0f64, 1.0f64);
    let mut n = 1;
    loop {
        let q = z / f64::from(n);
        term *= q * q;
        sum += term;
        n += 1;
        if term < eps {
            return sum;
        }
    }
}

/// Kontakt's four sinc tables (`__GLOBAL__sub_I_Core_ALL.cpp`, 0x2a3bd0).
pub struct SincTables {
    pub ultra_up: SincTable,
    pub ultra_down: SincTable,
    pub high_up: SincTable,
    pub high_down: SincTable,
}

/// The tables, built once: [`warm_sinc_tables`] at load, never first on the
/// audio thread.
pub fn sinc_tables() -> &'static SincTables {
    // layout:allow(static) Kontakt's four sinc tables: constants computed once from fixed numbers, never written after, the same for every patch
    static TABLES: std::sync::OnceLock<SincTables> = std::sync::OnceLock::new();
    TABLES.get_or_init(|| SincTables {
        ultra_up: SincTable::new(25, 0.9, 5.6),
        ultra_down: SincTable::new(25, 1.03, 9.0),
        high_up: SincTable::new(9, 0.82, 6.6),
        high_down: SincTable::new(9, 1.03, 9.0),
    })
}

/// Build the sinc tables now (a patch that plays High or Ultra calls this
/// when it loads, so the audio thread only reads them).
pub fn warm_sinc_tables() {
    let _ = sinc_tables(); // built for their side effect: the OnceLock is filled
}

/// The table, its phase stride and its gain at `step`.
fn sinc_kernel(interp: Interp, step: f32) -> (&'static SincTable, f32, f32) {
    let tables = sinc_tables();
    let (up, down) = match interp {
        Interp::KontaktHigh => (&tables.high_up, &tables.high_down),
        _ => (&tables.ultra_up, &tables.ultra_down),
    };
    if step > 1.0 {
        (down, PHASES as f32 / step, 1.0 / step)
    } else {
        (up, PHASES as f32, 1.0)
    }
}

/// Frames a sinc read at `step` reaches on either side of its frame.
#[must_use]
pub fn sinc_reach(interp: Interp, step: f32) -> usize {
    let (table, s, _) = sinc_kernel(interp, step);
    (table.len() as f32 / s).ceil() as usize + 2
}

/// The sinc read at `frac` past frame `center` of `window`; frames outside
/// it are silence. Fused multiply-adds tap by tap, left side then right
/// (Kontakt sums in four lanes, `FillBlock_ResWS` 0x4d2254–0x4d2414, so the
/// last bits may differ).
#[must_use]
pub fn sinc(interp: Interp, step: f32, frac: f32, window: &[[f32; 2]], center: usize) -> [f32; 2] {
    let (table, s, g) = sinc_kernel(interp, step);
    let m = table.len() as i32;
    let mut acc = [0.0f32; 2];
    let mut tap = |x: f32, at: Option<usize>| {
        let i = x as i32;
        let k = i as usize;
        let c = (x - i as f32).mul_add(table.d[k], table.t[k]);
        if let Some(y) = at.and_then(|a| window.get(a)) {
            acc[0] = c.mul_add(y[0], acc[0]);
            acc[1] = c.mul_add(y[1], acc[1]);
        }
    };
    let mut x = s * frac;
    let mut k = 0usize;
    while (x as i32) < m {
        tap(x, center.checked_sub(k));
        x += s;
        k += 1;
    }
    let mut x = s * (1.0 - frac);
    let mut k = 0usize;
    while (x as i32) < m {
        tap(x, Some(center + 1 + k));
        x += s;
        k += 1;
    }
    [acc[0] * g, acc[1] * g]
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: Layout = Layout {
        start: 0,
        end: 1 << 40,
        looped: None,
    };

    #[test]
    fn a_step_within_1e_4_of_one_copies_frames() {
        let mut cur = Cursor { pos: 7, frac: 0.3 };
        let mut out = vec![Tap::default(); 3];
        assert!(block(&OPEN, &mut cur, 1.000_05, &mut out));
        assert_eq!(cur, Cursor { pos: 10, frac: 0.3 });
        assert_eq!(out[2], Tap { at: 9, frac: 0.3 });
    }

    #[test]
    fn lagrange_passes_through_its_frames() {
        assert_eq!(lagrange(0.0, 3.0, -1.0, 2.0, 5.0), -1.0);
        let mid = lagrange(0.5, 0.0, 1.0, 1.0, 0.0);
        assert!((mid - 1.125).abs() < 1e-6, "{mid}");
    }

    #[test]
    fn the_quad_kernel_keeps_four_lanes_stepping_by_four_steps() {
        let s = 1.003_5f32;
        let mut out = vec![Tap::default(); 64];
        let (mut rel, mut frac) = (300, 0.25f32);
        let o = quad(1000, &mut rel, &mut frac, s, 510, &mut out, 0);
        assert_eq!(o, 64);
        // Lane 0 of the second quad is p + 4s, not ((p+s)+s)+s+s.
        let p = 0.25f32 + 300.0;
        let next = s * 4.0 + p;
        assert_eq!(out[4].at, 1000 + next as i64);
        assert_eq!(out[4].frac, next - (next as i32) as f32);
        let lane1 = p + s;
        assert_eq!(out[1].frac, lane1 - (lane1 as i32) as f32);
    }

    #[test]
    fn a_quad_call_from_an_unaligned_output_runs_scalar_to_the_alignment() {
        let s = 1.003_5f32;
        let mut out = vec![Tap::default(); 16];
        let (mut rel, mut frac) = (10, 0.5f32);
        let o = quad(0, &mut rel, &mut frac, s, 510, &mut out, 1);
        assert_eq!(o, 16);
        // Outputs 1..4 step one at a time, then lanes from output 4.
        let mut p = 10.5f32;
        for tap in &out[1..4] {
            assert_eq!(tap.frac, p - (p as i32) as f32);
            p += s;
        }
        assert_eq!(out[4].frac, p - (p as i32) as f32);
    }

    /// Across cache seams, block after block, the reads walk the line the
    /// step draws: never back, never more than a frame off it.
    #[test]
    fn the_reads_follow_the_step_across_cache_seams() {
        for step in [0.918_75f32, 1.25, 0.8, 1.6] {
            let mut cur = Cursor::default();
            let mut out = [Tap::default(); KONTAKT_BLOCK];
            let mut last = -1.0f64;
            for b in 0..40 {
                block(&OPEN, &mut cur, step, &mut out);
                for (k, t) in out.iter().enumerate() {
                    let x = t.at as f64 + f64::from(t.frac);
                    let want = (b * KONTAKT_BLOCK + k) as f64 * f64::from(step);
                    assert!((0.0..1.0).contains(&t.frac), "{step} frac {}", t.frac);
                    assert!(x > last, "{step}: {x} after {last}");
                    assert!((x - want).abs() < 0.05, "{step} at {b}/{k}: {x} vs {want}");
                    last = x;
                }
            }
        }
    }

    /// At a loop's fold the reads go one frame at a time, and the logical
    /// cursor maps back into the loop.
    #[test]
    fn a_loop_folds_logical_frames_into_its_span() {
        let layout = Layout {
            start: 0,
            end: 2000,
            looped: Some((1000, 1500)),
        };
        assert_eq!(layout.map(1499), 1499);
        assert_eq!(layout.map(1500), 1000);
        assert_eq!(layout.map(2001), 1001);
        assert_eq!(layout.frame(-1), None);
        // Before the fold the kernel stops short of the loop's end.
        assert_eq!(cache_window(&layout, 1497).map(|(_, l)| l), Some(1498 - 1024));
        let mut cur = Cursor { pos: 1490, frac: 0.0 };
        let mut out = [Tap::default(); 32];
        block(&layout, &mut cur, 0.75, &mut out);
        let mut prev = 1489.0;
        for t in out {
            let x = t.at as f64 + f64::from(t.frac);
            assert!((x - prev - 0.75).abs() < 1e-3 || prev == 1489.0, "{x} after {prev}");
            prev = x;
        }
    }

    #[test]
    fn the_sinc_tables_start_at_the_cutoff_and_end_at_the_kaiser_floor() {
        let tables = sinc_tables();
        for (table, taps, fc, beta) in [
            (&tables.ultra_up, 25, 0.9f32, 5.6f32),
            (&tables.ultra_down, 25, 1.03, 9.0),
            (&tables.high_up, 9, 0.82, 6.6),
            (&tables.high_down, 9, 1.03, 9.0),
        ] {
            let m = (taps - 1) / 2 * PHASES;
            assert_eq!(table.len(), m);
            assert_eq!(table.t[0], fc);
            let u = (m as f64 / 128.0) * std::f64::consts::PI;
            let sinc = ((u * f64::from(fc)).sin() / u) as f32;
            let w = (1.0 / bessel_i0(f64::from(beta) * 0.5)) as f32;
            assert_eq!(table.t[m], sinc * w);
            assert_eq!(table.d[m], 0.0);
        }
        // I0(5.6) and I0(9): the series is of beta/2
        assert!((bessel_i0(5.6 * 0.5) - 46.737_55).abs() < 1e-3);
        assert!((bessel_i0(9.0 * 0.5) - 1_093.588_4).abs() < 1e-3);
    }

    /// KONTRA's pins (an independent evaluation of the decoded formula), as
    /// f32 bit patterns.
    #[test]
    fn the_sinc_table_values_are_pinned() {
        let t = sinc_tables();
        let pins: [(&SincTable, usize, u32); 8] = [
            (&t.ultra_up, 1, 0x3f66_618a),
            (&t.ultra_up, 128, 0x3dc5_ed0c),
            (&t.ultra_up, 700, 0x3c05_3648),
            (&t.ultra_down, 64, 0x3f21_9946),
            (&t.ultra_down, 1535, 0x37ba_ce1b),
            (&t.high_up, 100, 0x3ea7_c49b),
            (&t.high_up, 511, 0xba0d_b3d8),
            (&t.high_down, 256, 0x3c1d_9f06),
        ];
        for (table, k, bits) in pins {
            assert_eq!(table.t[k].to_bits(), bits, "t[{k}] = {}", table.t[k]);
        }
    }

    #[test]
    fn the_sinc_passes_a_constant_at_unity_up_and_down() {
        let window = vec![[1.0f32, -0.5]; 512];
        for interp in [Interp::KontaktHigh, Interp::KontaktUltra] {
            for step in [0.75f32, 1.0035, 1.5, 3.0] {
                assert!(sinc_reach(interp, step) <= SINC_REACH || step > 3.0);
                for frac in [0.0f32, 0.25, 0.731] {
                    let [l, r] = sinc(interp, step, frac, &window, 256);
                    assert!((l - 1.0).abs() < 0.02, "{interp:?} {step} {frac}: {l}");
                    assert!((r + 0.5).abs() < 0.01, "{interp:?} {step} {frac}: {r}");
                }
            }
        }
    }

    /// High and Ultra step the cursor by `trunc(step + frac)` a frame.
    #[test]
    fn a_sinc_block_steps_its_cursor_frame_by_frame() {
        let mut cur = Cursor { pos: 10, frac: 0.5 };
        let mut out = [Tap::default(); 4];
        assert!(!sinc_block(&mut cur, 1.25, &mut out));
        let at: Vec<(i64, f32)> = out.iter().map(|t| (t.at, t.frac)).collect();
        assert_eq!(at, [(10, 0.5), (11, 0.75), (13, 0.0), (14, 0.25)]);
        assert_eq!((cur.pos, cur.frac), (15, 0.5));
        assert_eq!(Interp::parse("kontakt_ultra"), Interp::KontaktUltra);
        assert!(Interp::parse("kontakt_high").is_sinc());
    }

    /// The serial kernel steps its cursor one frame at a time; over a run
    /// its fractions drift from the four-lane kernel's by f32 rounding only,
    /// and both read the same frames to within a step.
    #[test]
    fn the_serial_kernel_steps_one_frame_at_a_time() {
        let layout = Layout {
            start: 0,
            end: 100_000,
            looped: None,
        };
        let step = 1.003_7f32;
        let (mut a, mut b) = (Cursor { pos: 1, frac: 0.25 }, Cursor { pos: 1, frac: 0.25 });
        let (mut qa, mut qb) = ([Tap::default(); KONTAKT_BLOCK], [Tap::default(); KONTAKT_BLOCK]);
        block(&layout, &mut a, step, &mut qa);
        block_serial(&layout, &mut b, step, &mut qb);
        let mut p = 0.25f32 + 1.0;
        for t in &qb[..] {
            let i = p as i32;
            assert_eq!(t.at, i64::from(i));
            assert_eq!(t.frac, p - i as f32);
            p += step * 1.0;
        }
        for (x, y) in qa.iter().zip(&qb) {
            let (lx, ly) = (x.at as f64 + f64::from(x.frac), y.at as f64 + f64::from(y.frac));
            assert!((lx - ly).abs() < 1e-3, "{lx} {ly}");
        }
        assert!(
            qa.iter().zip(&qb).any(|(x, y)| x.frac != y.frac),
            "the kernels differ in the last bits"
        );
    }
}
