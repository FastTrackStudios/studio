//! Kontakt 8.7.1's flexible envelope (`BEnvelopeFM7`) as a voice's
//! amplitude, at its control rate.
//!
//! Ported from KONTRA (FastTrackStudios/kontra, Apache-2.0, © DerpcatMusic
//! and contributors): `crates/engine/voice/src/envelope.rs` `Flex`/`FlexRun`
//! @ ce0988ea7, 7c3c77980; the curve knob's ratio `flex_ratio`
//! (`crates/base/law/src/formula.rs`) and the point routes
//! (`crates/engine/plan/src/modulation.rs` `point_factor`, `moved_point`)
//! @ d3747195d. Changed: the table is built from the spec's segments, the
//! depth applied by the caller. Decoded there from the macOS arm64 binary
//! (addresses below).
//!
//! `SetStage` (0x67058c) and `Modulate` (0x6706a0) leave a stage table:
//! per stage the seconds, the target level (at least 1e-12) and the level
//! ratio `q = (1/f − 1)²` of the point's curve knob. `NextStage` (0x670bb0)
//! runs each stage as the recurrence `v ← a + r·v` over
//! `N = round(seconds·steps/s − carry)` control steps, `r = q^(1/N)`. The
//! envelope starts from the last point's level; a first stage over 100 ms
//! waits 5 ms at that level; the sustain stage repeats while the key is
//! down; the key-up (`Terminate` 0x5764c0) takes the stage after the
//! sustain from the next step, its time cut to the share of the swing the
//! level has left. One value per 32-frame step, ramped linearly over the
//! next step (one step late), as `ProcessVoice` does the AHDSR's.
//!
//! The fork's exact law took CSSS marcato from −38.6 to −59.7/−98 dB and
//! legato to −77..−102 dB against Kontakt renders.
//!
//! Plain arithmetic on inline state: no allocation.

/// Frames per control step.
const STEP: u32 = 32;

/// Stages a table holds (Kontakt's flexible envelope has at most 32 points).
pub const STAGES: usize = 32;

/// The level ratio `q` of a point's curve knob `c` (0..1, 0.5 linear):
/// `(1/f − 1)²`, `f` the knob's piecewise square (0x140ae5a10).
#[must_use]
pub fn curve_ratio(c: f32) -> f32 {
    let f = if c == 0.0 {
        0.5
    } else if c < 0.001 {
        0.001 * 0.002
    } else if c > 0.999 {
        (4.0 - 1.998) * 0.999 - 1.0
    } else if c <= 0.5 {
        2.0 * c * c
    } else {
        (4.0 - 2.0 * c) * c - 1.0
    };
    (1.0 / f - 1.0).powi(2)
}

/// A point route's factor from its source `x` (0..=1): Kontakt's family H
/// template `1 − (1 − x)·|intensity|`, the source mirrored (`1 − x`) for a
/// negative intensity (`BGroup::GenSysModScript` 0x4ba038).
#[must_use]
pub fn point_factor(x: f32, intensity: f32) -> f32 {
    let x = if intensity < 0.0 { 1.0 - x } else { x };
    1.0 - (1.0 - x.clamp(0.0, 1.0)) * intensity.abs()
}

/// What a point route moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointParam {
    /// `fm7_levelN`: the level is replaced by `level·m` (at least 1e-12).
    Level,
    /// `fm7_timeN`: the time is multiplied by `m³` (`fcubic`; at least 1 ms).
    Time,
}

/// A flexible envelope's stage table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Table {
    /// Per stage: seconds, target level and level ratio `q`.
    stages: [[f32; 3]; STAGES],
    /// The last stage's index; the envelope starts at its level.
    last: u8,
    /// The sustain stage, −1 for none.
    sustain: i8,
    /// The stage before the one the sustain wraps to.
    wrap: i8,
    /// Whether the sustain stage repeats while the key is down.
    wraps: bool,
    steps_per_second: f32,
}

impl Table {
    /// The table of `points` `(ms, level, curve knob)`, holding at `sustain`
    /// (or, with `loop_from`, cycling back to it from the sustain while the
    /// key is down), at `rate` Hz. `None` for no points or more than
    /// [`STAGES`].
    #[must_use]
    pub fn new(points: &[(f32, f32, f32)], sustain: Option<usize>, loop_from: Option<usize>, rate: u32) -> Option<Self> {
        if points.is_empty() || points.len() > STAGES {
            return None;
        }
        let mut stages = [[0.0; 3]; STAGES];
        for (s, &(ms, level, curve)) in stages.iter_mut().zip(points) {
            *s = [ms.max(1.0) * 0.001, level.clamp(0.0, 1.0).max(1e-12), curve_ratio(curve)];
        }
        let sustain = sustain.filter(|&s| s < points.len());
        Some(Self {
            stages,
            last: (points.len() - 1) as u8,
            sustain: sustain.map_or(-1, |s| s as i8),
            wrap: match (sustain, loop_from) {
                (Some(s), Some(from)) if from <= s => from as i8 - 1,
                (Some(s), _) => s as i8 - 1,
                _ => -1,
            },
            wraps: sustain.is_some(),
            steps_per_second: rate as f32 / STEP as f32,
        })
    }

    /// Point `n` (0-based) moved by a route's factor `m`, as
    /// `BEnvelopeFM7::Modulate` writes it; a point past the table is left.
    pub fn move_point(&mut self, n: usize, param: PointParam, m: f32) {
        if n > usize::from(self.last) {
            return;
        }
        let s = &mut self.stages[n];
        match param {
            PointParam::Level => s[1] = (s[1] * m).max(1e-12),
            PointParam::Time => s[0] = (s[0] * m * m * m).max(0.001),
        }
    }
}

/// A running flexible envelope.
#[derive(Clone, Copy, Debug)]
pub struct Flex {
    table: Table,
    v: f32,
    left: u64,
    r: f32,
    a: f32,
    next: i32,
    carry: f32,
    done: bool,
    prev: f32,
    cur: f32,
    phase: u32,
    started: bool,
}

impl Flex {
    /// `Reset` (0x576470): from the last stage's level, before stage 0.
    #[must_use]
    pub fn new(table: Table) -> Self {
        let mut run = Self {
            table,
            v: table.stages[usize::from(table.last)][1],
            left: 0,
            r: 1.0,
            a: 0.0,
            next: -1,
            carry: 0.0,
            done: false,
            prev: 0.0,
            cur: 0.0,
            phase: 0,
            started: false,
        };
        run.next_stage();
        run
    }

    /// `NextStage` (0x670bb0).
    fn next_stage(&mut self) {
        let t = &self.table;
        let index = self.next;
        if i32::from(t.last) < index {
            self.r = 1.0;
            self.a = 0.0;
            self.done = true;
            self.left = 0xffff;
            return;
        }
        let at = index.max(0) as usize;
        let v = self.v;
        let [mut seconds, mut target, mut q] = t.stages[at];
        let mut set_up = at as i32;
        if index < 0 && 0.1 < seconds {
            // a first stage over 100 ms waits 5 ms at the start level
            target = t.stages[usize::from(t.last)][1];
            q = 1.0;
            set_up = -1;
            seconds = 0.005;
        } else if at as i32 == i32::from(t.sustain) + 1 {
            // the release's first stage takes the share of its time the
            // level has left to go
            seconds = release_seconds(v, target, q, seconds);
        }
        let steps = (seconds * t.steps_per_second - self.carry).max(0.0);
        let n = (steps + 0.5) as u64;
        self.carry = n as f32 - steps;
        let n = n.max(1);
        self.left = n;
        let (r, a) = if 0.99999 < q && q < 1.00001 {
            (1.0, (target - v) / n as f32)
        } else {
            let mut qq = q;
            if v * q < -1000.0 {
                qq = -1000.0 / v;
            }
            if 1000.0 < v * q {
                qq = 1000.0 / v;
            }
            let r = f64::from(qq).powf(1.0 / n as f64) as f32;
            (r, ((target - v * qq) / (1.0 - qq)) * (1.0 - r))
        };
        self.r = r;
        self.a = if a.abs() < 1e-30 { 0.0 } else { a };
        if set_up == i32::from(t.sustain) && t.wraps {
            set_up = i32::from(t.wrap);
        }
        self.next = set_up + 1;
    }

    /// One control step's level (`Generate` 0x670efc); 0 once done.
    fn step(&mut self) -> f32 {
        if self.done {
            return 0.0;
        }
        self.v = self.a + self.r * self.v;
        self.left -= 1;
        if self.left == 0 {
            self.next_stage();
        }
        self.v
    }

    /// One control step's level, unramped, for a flex envelope that runs
    /// beside an AHDSR (the AHDSR ramps the product).
    pub fn step_value(&mut self) -> f32 {
        self.step()
    }

    /// The key-up (`Terminate` 0x5764c0): the stage after the sustain from
    /// the next step.
    pub fn release(&mut self) {
        if self.done {
            return;
        }
        self.next = i32::from(self.table.sustain) + 1;
        self.left = 1;
    }

    /// The next frame's level, the step values ramped one step late.
    pub fn tick(&mut self) -> f32 {
        if self.phase == 0 {
            let v = self.step().max(0.0);
            if self.started {
                self.prev = self.cur;
            } else {
                self.prev = v;
                self.started = true;
            }
            self.cur = v;
        }
        let level = self.prev + (self.phase as f32 * 0.031_25) * (self.cur - self.prev);
        self.phase = (self.phase + 1) % STEP;
        level
    }

    /// Past its last stage and its ramp.
    #[must_use]
    pub fn is_off(&self) -> bool {
        self.done && self.phase == 0
    }
}

/// `NextStage`'s time for the first stage after the sustain, from level `v`
/// toward `target` along ratio `q`: the share of `seconds` a full swing
/// (between −1.05 and 1.05) has left.
fn release_seconds(v: f32, target: f32, q: f32, seconds: f32) -> f32 {
    if v == target {
        return 0.0;
    }
    let d = if v < target {
        if !(-1.05 < v && -1.05 < target) {
            return seconds;
        }
        if 1.0 <= q {
            return seconds * ((target - v) / (target + 1.05));
        }
        f64::from(((v + 1.05) * (q - 1.0)) / (target + 1.05))
    } else {
        if !(v < 1.05 && target < 1.05) {
            return seconds;
        }
        if 1.0 <= q {
            return seconds * ((v - target) / (1.05 - target));
        }
        ((f64::from(q) - 1.0) * f64::from(v - 1.05)) / f64::from(target - 1.05)
    };
    let ratio = (d + 1.0).ln() / f64::from(q.ln());
    ((1.0 - ratio) * f64::from(seconds)) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The curve knob 0.75's ratio, `f = (4 − 1.5)·0.75 − 1 = 0.875`.
    fn q75() -> f32 {
        let f = 0.875f32;
        (1.0 / f - 1.0) * (1.0 / f - 1.0)
    }

    #[test]
    fn the_curve_knob_is_linear_at_a_half() {
        assert!((curve_ratio(0.5) - 1.0).abs() < 1e-6);
        assert!((curve_ratio(0.75) - q75()).abs() < 1e-6);
        assert!(curve_ratio(0.25) > 1.0);
    }

    /// The release's first stage takes the share of its time the level has
    /// left: from full toward 0 along q(0.75), 248 ms becomes 244.96 ms.
    #[test]
    fn a_release_from_full_takes_its_time_less_the_swing_past_full() {
        let s = release_seconds(1.0, 1e-12, q75(), 0.248);
        assert!((s - 0.244_96).abs() < 1e-5, "{s}");
        assert_eq!(release_seconds(0.5, 0.5, q75(), 0.248), 0.0);
        let s = release_seconds(0.5, 0.0, 1.0, 0.1);
        assert!((s - 0.1 * 0.5 / 1.05).abs() < 1e-7, "{s}");
    }

    /// Each stage reaches its level in `round(seconds · rate)` steps along
    /// `v ← a + r·v`, holds at the sustain until the key-up, and ends after
    /// the release; a first stage over 100 ms waits 5 ms first (KONTRA
    /// ce0988ea7's test, at 48 kHz: 1500 steps a second).
    #[test]
    fn a_flex_envelope_steps_its_stages_holds_and_releases() {
        let table = Table::new(&[(10.0, 1.0, 0.5), (300.0, 0.5, 0.75), (20.0, 0.0, 0.5)], Some(1), None, 48_000).unwrap();
        let mut run = Flex::new(table);
        let up: Vec<f32> = (0..15).map(|_| run.step()).collect();
        assert!((up[14] - 1.0).abs() < 1e-6, "{up:?}");
        assert!((up[0] - 1.0 / 15.0).abs() < 1e-6);
        let down: Vec<f32> = (0..450).map(|_| run.step()).collect();
        assert!((down[449] - 0.5).abs() < 1e-4, "{}", down[449]);
        for _ in 0..1000 {
            assert!((run.step() - 0.5).abs() < 1e-4);
        }
        run.release();
        run.step();
        let mut steps = 0;
        while !run.done {
            run.step();
            steps += 1;
        }
        assert!((14..=15).contains(&steps), "{steps}");
        assert!(run.v.abs() < 1e-6, "{}", run.v);
        let slow = Table::new(&[(200.0, 1.0, 0.5), (10.0, 0.0, 0.5)], Some(0), None, 48_000).unwrap();
        let mut run = Flex::new(slow);
        for _ in 0..8 {
            assert!(run.step() < 1e-9);
        }
        assert!(run.step() > 0.0);
    }

    /// The frames ramp each step's value one step late: the first value
    /// holds over the first 32 frames.
    #[test]
    fn the_frames_ramp_one_step_late() {
        let table = Table::new(&[(1.0, 0.5, 0.5), (4000.0, 0.5, 0.5), (10.0, 0.0, 0.5)], Some(1), None, 48_000).unwrap();
        let mut run = Flex::new(table);
        let out: Vec<f32> = (0..32 * 4).map(|_| run.tick()).collect();
        // from the last level (0) to 0.5 over round(1.5) = 2 steps
        assert!(out[..32].iter().all(|&g| (g - 0.25).abs() < 1e-6), "{:?}", &out[..33]);
        assert!((out[48] - 0.375).abs() < 1e-6, "{}", out[48]);
        assert!((out[64] - 0.5).abs() < 1e-6, "{}", out[64]);
    }

    /// A level route replaces the level by `level·m` (held at 1e-12): CSSS
    /// Violin I's "rel p" release groups shape levels 1–2 by CC36, whose
    /// table is 0 where the script sets it, so the release is silent
    /// (KONTRA d3747195d: probe −29.6 → −54.5 dB). A time route scales the
    /// time by `m³`, at least 1 ms.
    #[test]
    fn point_routes_move_levels_and_times() {
        let points = [(5.0, 1.0, 0.5), (500.0, 1.0, 0.5), (300.0, 0.0, 0.5)];
        let mut table = Table::new(&points, Some(1), None, 48_000).unwrap();
        let m = point_factor(0.0, 1.0);
        table.move_point(0, PointParam::Level, m);
        table.move_point(1, PointParam::Level, m);
        let mut run = Flex::new(table);
        assert!((0..32 * 100).map(|_| run.tick()).all(|g| g < 1e-9));
        let mut t = Table::new(&points, Some(1), None, 48_000).unwrap();
        t.move_point(0, PointParam::Time, 0.5);
        assert!((t.stages[0][0] - 0.005 * 0.125).abs() < 1e-9 || t.stages[0][0] == 0.001);
        t.move_point(9, PointParam::Time, 0.0);
        assert_eq!(point_factor(1.0, 1.0), 1.0);
        assert_eq!(point_factor(0.0, -1.0), 1.0);
        assert!((point_factor(0.5, 0.5) - 0.75).abs() < 1e-6);
    }
}
