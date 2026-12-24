//! The filters in the feedback loop ([`delay::filters`]): their sections,
//! the bank that runs them on one side of the loop, and the curve a panel
//! draws of them ([`response`]), which is worked out from the same sections.
//!
//! A filter is one to four sections in a row. Its frequency, gain and Q
//! glide (a few milliseconds, so a turned knob doesn't zip); a change of
//! shape or slope, and switching it on or off, fades it out and in again.
//! Nothing here allocates.

use delay::filters::{BANDS, Band, MAX_GAIN_DB, MAX_HZ, MAX_Q, MIN_HZ, MIN_Q, Routing, SLOPES, Shape, sides};
use dsp_core::audio::biquad::{Biquad, FilterType};

/// The most sections one filter runs.
pub const SECTIONS: usize = 4;
/// Samples between two steps of a glide.
const STEP: u32 = 16;

/// A complex number, for a response.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Complex {
    re: f64,
    im: f64,
}

impl Complex {
    const ONE: Complex = Complex { re: 1.0, im: 0.0 };
    const ZERO: Complex = Complex { re: 0.0, im: 0.0 };
    fn add(self, o: Complex) -> Complex {
        Complex {
            re: self.re + o.re,
            im: self.im + o.im,
        }
    }
    fn scale(self, by: f64) -> Complex {
        Complex {
            re: self.re * by,
            im: self.im * by,
        }
    }
    fn times(self, o: Complex) -> Complex {
        Complex {
            re: self.re * o.re - self.im * o.im,
            im: self.re * o.im + self.im * o.re,
        }
    }
    fn over(self, o: Complex) -> Complex {
        let by = 1.0 / (o.re * o.re + o.im * o.im).max(1e-300);
        self.times(Complex {
            re: o.re * by,
            im: -o.im * by,
        })
    }
    fn norm(self) -> f64 {
        self.re.hypot(self.im)
    }
}

/// What a biquad does at `w` radians a sample.
fn at_w(section: &Biquad, w: f64) -> Complex {
    let z1 = Complex { re: w.cos(), im: -w.sin() };
    let z2 = z1.times(z1);
    let top = Complex { re: section.b0, im: 0.0 }
        .add(z1.scale(section.b1))
        .add(z2.scale(section.b2));
    let under = Complex::ONE.add(z1.scale(section.a1)).add(z2.scale(section.a2));
    top.over(under)
}

/// A first-order section `(b0 s + b1) / (a0 s + a1)`, `s` in units of the
/// corner `hz`, by the bilinear transform with the corner kept in place.
fn first_order(section: &mut Biquad, [b0, b1, a0, a1]: [f64; 4], hz: f64, rate: f64) {
    let k = 1.0 / (core::f64::consts::PI * hz / rate).tan();
    let by = 1.0 / a0.mul_add(k, a1);
    section.b0 = b0.mul_add(k, b1) * by;
    section.b1 = (b1 - b0 * k) * by;
    section.b2 = 0.0;
    section.a1 = (a1 - a0 * k) * by;
    section.a2 = 0.0;
}

/// Tune `sections` to filter `band` at `rate`; how many it takes.
fn design(band: &Band, rate: f64, sections: &mut [Biquad; SECTIONS]) -> usize {
    let hz = band.hz.clamp(MIN_HZ, MAX_HZ).min(rate * 0.45);
    let q = band.q.clamp(MIN_Q, MAX_Q);
    let gain = band.gain_db.clamp(-MAX_GAIN_DB, MAX_GAIN_DB);
    let slope = SLOPES[band.slope.min(SLOPES.len() - 1)];
    let order = (slope / 6) as usize;
    // Sections in a row for the shapes that aren't cuts: each narrows it.
    let rows = order.div_ceil(2);
    match band.shape {
        Shape::LowCut | Shape::HighCut => {
            let low = band.shape == Shape::LowCut;
            let mut used = 0;
            if order % 2 == 1 {
                let law = if low { [1.0, 0.0, 1.0, 1.0] } else { [0.0, 1.0, 1.0, 1.0] };
                first_order(&mut sections[0], law, hz, rate);
                used = 1;
            }
            // A Butterworth cut's own Qs, the sharpest one turned by ours.
            let pairs = order / 2;
            for pair in 0..pairs {
                let angle = core::f64::consts::PI * (2.0 * pair as f64 + 1.0 + (order % 2) as f64) / (2.0 * order as f64);
                let own = 1.0 / (2.0 * angle.cos());
                let own = if pair + 1 == pairs {
                    own * q * core::f64::consts::SQRT_2
                } else {
                    own
                };
                let kind = if low { FilterType::Highpass } else { FilterType::Lowpass };
                sections[used].set(kind, hz, own.max(0.05), rate);
                used += 1;
            }
            used
        }
        Shape::LowShelf | Shape::HighShelf if order == 1 => {
            let half = 10.0_f64.powf(gain / 40.0);
            let law = if band.shape == Shape::LowShelf {
                [1.0, half, 1.0, 1.0 / half]
            } else {
                [half, 1.0, 1.0 / half, 1.0]
            };
            first_order(&mut sections[0], law, hz, rate);
            1
        }
        shape => {
            let gain_db = gain / rows as f64;
            for section in &mut sections[..rows] {
                let kind = match shape {
                    Shape::Bell => FilterType::Peak { gain_db },
                    Shape::LowShelf => FilterType::LowShelf { gain_db },
                    Shape::HighShelf => FilterType::HighShelf { gain_db },
                    Shape::BandPass => FilterType::Bandpass,
                    _ => FilterType::Notch,
                };
                section.set(kind, hz, q, rate);
            }
            rows
        }
    }
}

/// Whether filter `at` works on side `ch` (0 left) under `routing`.
fn routed(routing: Routing, at: usize, ch: usize) -> bool {
    routing != Routing::PerChannel || at % 2 == ch
}

/// One filter, running.
struct Running {
    /// As it's set, and as it sounds now (its frequency, gain and Q glide).
    wanted: Band,
    now: Band,
    sections: [Biquad; SECTIONS],
    used: usize,
    /// How far it's faded in, and how far it should be.
    amount: f64,
    moving: bool,
    countdown: u32,
}

impl Running {
    fn new(at: usize) -> Running {
        Running {
            wanted: Band::new(at),
            now: Band::new(at),
            sections: core::array::from_fn(|_| Biquad::new()),
            used: 0,
            amount: 0.0,
            moving: false,
            countdown: 0,
        }
    }

    fn retune(&mut self, rate: f64) {
        self.used = design(&self.now, rate, &mut self.sections);
    }

    /// One step of a glide, where it's still going somewhere.
    fn glide(&mut self, rate: f64) {
        if !self.moving {
            return;
        }
        if self.countdown > 0 {
            self.countdown -= 1;
            return;
        }
        self.countdown = STEP - 1;
        // 4 ms a time constant.
        let by = 1.0 - (-f64::from(STEP) / (0.004 * rate)).exp();
        let near = |now: f64, wanted: f64, enough: f64| {
            if (wanted - now).abs() < enough {
                wanted
            } else {
                now + by * (wanted - now)
            }
        };
        let (now, wanted) = (&mut self.now, &self.wanted);
        now.hz = near(now.hz.ln(), wanted.hz.ln(), 1e-3).exp();
        now.q = near(now.q.ln(), wanted.q.ln(), 1e-3).exp();
        now.gain_db = near(now.gain_db, wanted.gain_db, 1e-2);
        if (now.hz.ln() - wanted.hz.ln()).abs() < 1e-9 && (now.q.ln() - wanted.q.ln()).abs() < 1e-9 && now.gain_db == wanted.gain_db {
            (now.hz, now.q) = (wanted.hz, wanted.q);
            self.moving = false;
        }
        self.retune(rate);
    }

    /// Fade toward `share` of it, and swap in a new shape or slope once
    /// it's silent. `false` once it's off and faded out.
    fn fade(&mut self, share: f64, fade: f64, rate: f64) -> bool {
        let same = self.now.shape == self.wanted.shape && self.now.slope == self.wanted.slope;
        let to = if self.wanted.on && same { share } else { 0.0 };
        if self.amount < to {
            self.amount = (self.amount + fade).min(to);
        } else if self.amount > to {
            self.amount = (self.amount - fade).max(to);
            if self.amount == 0.0 {
                // What it rang with isn't to be heard when it comes back.
                self.clear();
            }
        } else if to == 0.0 {
            if same {
                return self.wanted.on && share > 0.0;
            }
            self.now = self.wanted;
            self.moving = false;
            self.retune(rate);
            self.clear();
        }
        true
    }

    fn clear(&mut self) {
        for section in &mut self.sections {
            section.reset();
        }
    }

    fn tick(&mut self, x: f64) -> f64 {
        self.sections[..self.used].iter_mut().fold(x, |y, section| section.tick(y, 0))
    }
}

/// The filters on one side of the loop.
pub struct Bank {
    ch: usize,
    rate: f64,
    fade: f64,
    routing: Routing,
    /// The routing playing: another waits for the filters to fade.
    playing: Routing,
    bands: [Running; BANDS],
    active: bool,
}

impl Bank {
    /// Side `ch`'s (0 left), every filter off.
    #[must_use]
    pub fn new(ch: usize) -> Bank {
        Bank {
            ch,
            rate: 48_000.0,
            fade: 1.0,
            routing: Routing::Serial,
            playing: Routing::Serial,
            bands: core::array::from_fn(Running::new),
            active: false,
        }
    }

    /// Set the filters. They glide and fade to it from the next sample on.
    pub fn set(&mut self, bands: &[Band; BANDS], routing: Routing, rate: f64) {
        let retuned = (self.rate - rate).abs() > 1e-9;
        self.rate = rate;
        // 8 ms from off to on.
        self.fade = 1.0 / (0.008 * rate);
        self.routing = routing;
        for (running, band) in self.bands.iter_mut().zip(bands) {
            if running.wanted == *band && !retuned {
                continue;
            }
            running.wanted = *band;
            if running.amount == 0.0 {
                // Nothing of it sounds: start where it's wanted.
                running.now = *band;
                running.moving = false;
                running.retune(rate);
                running.clear();
            } else {
                running.moving = true;
                if retuned {
                    running.retune(rate);
                }
            }
        }
        self.active = self.bands.iter().any(|b| b.wanted.on || b.amount > 0.0);
    }

    /// Whether any filter is on or fading.
    #[must_use]
    pub fn active(&self) -> bool {
        self.active
    }

    /// `x` through the filters.
    #[inline]
    pub fn tick(&mut self, x: f64) -> f64 {
        if !self.active {
            return x;
        }
        let changing = self.routing != self.playing;
        let mut any = false;
        let mut serial = x;
        // Parallel: what's picked out is summed, what a bell or a shelf
        // changes is added on, and the sound itself stays under them unless
        // something is picked out.
        let (mut picked, mut changed, mut most) = (0.0, 0.0, 0.0_f64);
        for (at, band) in self.bands.iter_mut().enumerate() {
            let share = if changing || !routed(self.playing, at, self.ch) {
                0.0
            } else {
                sides(band.wanted.pan)[self.ch]
            };
            let on = band.fade(share, self.fade, self.rate);
            any |= on || band.wanted.on;
            if band.amount == 0.0 {
                continue;
            }
            band.glide(self.rate);
            if self.playing == Routing::Parallel {
                let y = band.tick(x);
                if band.now.shape.passes() {
                    changed += band.amount * (y - x);
                } else {
                    picked += band.amount * y;
                    most = most.max(band.amount);
                }
            } else {
                let y = band.tick(serial);
                serial += band.amount * (y - serial);
            }
        }
        if changing && self.bands.iter().all(|b| b.amount == 0.0) {
            self.playing = self.routing;
        }
        self.active = any || changing;
        if self.playing == Routing::Parallel {
            (1.0 - most).mul_add(x, picked) + changed
        } else {
            serial
        }
    }

    /// Forget what's ringing, and be where the filters are set.
    pub fn reset(&mut self) {
        self.playing = self.routing;
        for (at, band) in self.bands.iter_mut().enumerate() {
            band.now = band.wanted;
            band.moving = false;
            band.retune(self.rate);
            band.clear();
            band.amount = if band.wanted.on && routed(self.playing, at, self.ch) {
                sides(band.wanted.pan)[self.ch]
            } else {
                0.0
            };
        }
    }
}

/// What the filters do to one side (0 left) of the sound at each of `hz`,
/// in dB, written into `out`: the curve a panel draws. One pass round the
/// loop; the `n`th repeat is `n` times it.
pub fn response(bands: &[Band; BANDS], routing: Routing, ch: usize, rate: f64, hz: &[f64], out: &mut [f64]) {
    let mut designed: [([Biquad; SECTIONS], usize, f64); BANDS] =
        core::array::from_fn(|_| (core::array::from_fn(|_| Biquad::new()), 0, 0.0));
    for (at, (band, (sections, used, amount))) in bands.iter().zip(&mut designed).enumerate() {
        if band.on && routed(routing, at, ch) {
            *used = design(band, rate, sections);
            *amount = sides(band.pan)[ch.min(1)];
        }
    }
    for (hz, out) in hz.iter().zip(out) {
        let w = core::f64::consts::TAU * hz.clamp(0.0, rate * 0.499) / rate;
        let (mut serial, mut picked, mut changed, mut most) = (Complex::ONE, Complex::ZERO, Complex::ZERO, 0.0_f64);
        for (band, (sections, used, amount)) in bands.iter().zip(&designed) {
            if *amount == 0.0 {
                continue;
            }
            let h = sections[..*used].iter().fold(Complex::ONE, |h, section| h.times(at_w(section, w)));
            let change = h.add(Complex { re: -1.0, im: 0.0 }).scale(*amount);
            serial = serial.times(Complex::ONE.add(change));
            if band.shape.passes() {
                changed = changed.add(change);
            } else {
                picked = picked.add(h.scale(*amount));
                most = most.max(*amount);
            }
        }
        let h = if routing == Routing::Parallel {
            Complex { re: 1.0 - most, im: 0.0 }.add(picked).add(changed)
        } else {
            serial
        };
        *out = 20.0 * h.norm().max(1e-10).log10();
    }
}

/// One filter's own curve, both sides, as if it were alone and on.
pub fn band_response(band: &Band, rate: f64, hz: &[f64], out: &mut [f64]) {
    let mut sections = core::array::from_fn(|_| Biquad::new());
    let used = design(band, rate, &mut sections);
    for (hz, out) in hz.iter().zip(out) {
        let w = core::f64::consts::TAU * hz.clamp(0.0, rate * 0.499) / rate;
        let h = sections[..used].iter().fold(Complex::ONE, |h, section| h.times(at_w(section, w)));
        *out = 20.0 * h.norm().max(1e-10).log10();
    }
}
