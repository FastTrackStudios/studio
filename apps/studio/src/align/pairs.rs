//! Compare both close microphones over the whole audition. A transient
//! can line up with the overheads while the drum loses its fundamental.
use super::*;

#[derive(Clone, Copy, PartialEq, serde::Serialize)]
pub(super) struct Reading {
    pub r: f64,
    pub low_dbfs: f64,
}

#[derive(Clone, PartialEq, serde::Serialize)]
pub(super) struct Pair {
    pub drum: &'static str,
    tracks: [TrackId; 2],
    pub before: Reading,
    pub after: Reading,
}

// Two-pole Butterworth high-pass at 20 Hz and low-pass at 120 Hz.
// Transposed direct form II, coefficients calculated once per excerpt.
fn filter(hz: f64, high: bool) -> impl FnMut(f64) -> f64 {
    let k = (std::f64::consts::PI * hz / RATE as f64).tan();
    let norm = (1. + std::f64::consts::SQRT_2 * k + k * k).recip();
    let b = if high { norm } else { k * k * norm };
    let b1 = if high { -2. * b } else { 2. * b };
    let a1 = 2. * (k * k - 1.) * norm;
    let a2 = (1. - std::f64::consts::SQRT_2 * k + k * k) * norm;
    let (mut z1, mut z2) = (0., 0.);
    move |x| {
        let y = b * x + z1;
        z1 = b1 * x - a1 * y + z2;
        z2 = b * x - a2 * y;
        y
    }
}

fn read(a: &Mic, b: &Mic, after: bool) -> Reading {
    let (fa, fb) = (a.value(after), b.value(after));
    let (mut hp, mut lp) = (filter(20., true), filter(120., false));
    let (mut xx, mut xy, mut yy, mut low) = (0., 0., 0., 0.);
    let len = a.audio.len().min(b.audio.len());
    for i in 0..len {
        let (x, y) = (f64::from(a.sample(i, fa)), f64::from(b.sample(i, fb)));
        xx += x * x;
        xy += x * y;
        yy += y * y;
        low += lp(hp(x + y)).powi(2);
    }
    Reading {
        r: xy / (xx * yy).sqrt().max(1e-15),
        low_dbfs: 10. * (low / len as f64).max(1e-18).log10(),
    }
}

impl Kit {
    pub(super) fn partners(&self) -> Vec<(&'static str, usize, usize)> {
        let mut pairs = Vec::new();
        for (drum, first, second) in [("kick", "in", "out"), ("snare", "top", "bottom")] {
            let find = |side: &str| {
                self.mics.iter().position(|m| {
                    let name = m.name.to_lowercase();
                    let mut words = name.split(|c: char| !c.is_alphanumeric());
                    !name.contains("trig") && words.clone().any(|w| w == drum) && words.any(|w| w == side || side == "bottom" && w == "bot")
                })
            };
            if let (Some(a), Some(b)) = (find(first), find(second))
                && a != b
            {
                pairs.push((drum, a, b));
            }
        }
        pairs
    }
    pub(super) fn readings(&self) -> Vec<Pair> {
        self.partners()
            .into_iter()
            .map(|(drum, i, j)| {
                let (a, b) = (&self.mics[i], &self.mics[j]);
                let before = read(a, b, false);
                let after = if a.apply || b.apply { read(a, b, true) } else { before };
                Pair {
                    drum,
                    tracks: [a.id, b.id],
                    before,
                    after,
                }
            })
            .collect()
    }
    pub(super) fn protect_pairs(&mut self) {
        for (_, i, j) in self.partners() {
            let (a, b) = (&self.mics[i], &self.mics[j]);
            let uncertain = [a, b].iter().any(|m| !m.apply && m.reason != "Reference");
            let old = read(a, b, false);
            let new = read(a, b, true);
            if uncertain || new.r < old.r - 0.001 || new.low_dbfs < old.low_dbfs - 0.01 {
                for n in [i, j] {
                    if n != self.reference {
                        let m = &mut self.mics[n];
                        m.apply = false;
                        m.reason = if uncertain { "Check pair" } else { "Keep pair" }.into();
                    }
                }
            }
        }
    }
}
