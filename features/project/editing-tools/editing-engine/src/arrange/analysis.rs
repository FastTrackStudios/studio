//! Recording measurements shared across editing commands. Times of attacks
//! and sounds are offsets, never rounded to the display grid.
use super::{BEFORE_ATTACK, Found, Heard, Kind, average, cleanup};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub(crate) struct Analysis {
    rate: u64,
    length: usize,
    quiet: Vec<[u64; 3]>,
    peak: u64,
    average: u64,
    levels: Vec<u64>,
    attacks: Vec<[u64; 3]>,
    between: Vec<(u8, [u64; 4])>,
}

impl Analysis {
    pub(crate) fn measure(heard: &Heard, tempo: &tempo_map::TempoMap, end: f64, resume: &dyn Fn() -> bool) -> Option<Self> {
        let samples = &heard.samples;
        let rate = heard.rate;
        if !resume() {
            return None;
        }
        let levels = cleanup::envelope(samples, rate).into_iter().map(f64::to_bits).collect();
        if !resume() {
            return None;
        }
        let notes = super::notes_of(heard, 0.5);
        let absolute = notes
            .iter()
            .map(|note| super::tightening::Note {
                at: heard.from + note.at,
                ..*note
            })
            .collect::<Vec<_>>();
        let quiet = std::cell::RefCell::new(std::collections::BTreeMap::new());
        let settings = super::tightening::Settings {
            material: super::tightening::Material::HarmonicInstrument,
            strength: 1.,
            window: 0.05,
            ..Default::default()
        };
        let around = ((heard.from - settings.window).max(0.), end + settings.window);
        for grid in [1, 2, 3, 4, 6, 8, 12, 16, 24, 32] {
            let moves = super::grid_moves(tempo, grid, around, &absolute, &settings);
            let _ = super::tightening::pieces(
                &moves,
                (heard.from, end),
                &|a, b| {
                    *quiet
                        .borrow_mut()
                        .entry((a.to_bits(), b.to_bits()))
                        .or_insert_with(|| super::quietest(heard, a, b))
                },
                &settings,
            );
        }
        let quiet = quiet
            .into_inner()
            .into_iter()
            .map(|((a, b), point)| [a, b, point.to_bits()])
            .collect();
        let attacks = notes
            .into_iter()
            .map(|note| {
                let attack = note.at;
                let before = (attack - BEFORE_ATTACK).max(0.);
                let cut = cleanup::zero_near(samples, rate, before, BEFORE_ATTACK / 2.);
                [attack.to_bits(), cut.to_bits(), note.strength.to_bits()]
            })
            .collect();
        if !resume() {
            return None;
        }
        let between = cleanup::between_phrases(samples, rate, &cleanup::Settings::default())
            .into_iter()
            .map(|found| {
                let kind = match found.kind {
                    Kind::Silence => 0,
                    Kind::Breath => 1,
                    Kind::Click => 2,
                    Kind::Noise => 3,
                };
                (kind, [found.start, found.end, found.peak_db, found.sure].map(f64::to_bits))
            })
            .collect();
        Some(Self {
            rate: rate.to_bits(),
            length: samples.len(),
            quiet,
            peak: samples.iter().fold(0_f64, |p, s| p.max(f64::from(s.abs()))).to_bits(),
            average: average(heard).to_bits(),
            levels,
            attacks,
            between,
        })
    }

    pub(super) fn quiet(&self, a: f64, b: f64) -> Option<f64> {
        let i = self
            .quiet
            .binary_search_by_key(&(a.to_bits(), b.to_bits()), |v| (v[0], v[1]))
            .ok()?;
        Some(f64::from_bits(self.quiet[i][2]))
    }

    pub(super) fn notes(&self, start: f64) -> Vec<super::tightening::Note> {
        self.attacks()
            .map(|[at, _, strength]| super::tightening::Note { at: start + at, strength })
            .collect()
    }

    pub(super) fn level(&self, by: super::Measure) -> Option<f64> {
        Some(f64::from_bits(match by {
            super::Measure::Peak => self.peak,
            super::Measure::Average => self.average,
            super::Measure::Lufs => return None,
        }))
    }

    pub(super) fn levels(&self) -> Vec<f64> {
        self.levels.iter().copied().map(f64::from_bits).collect()
    }

    pub(super) fn sounding(&self, settings: &cleanup::Settings) -> Vec<(f64, f64)> {
        cleanup::sounding_from(&self.levels(), f64::from_bits(self.rate), self.length, settings)
    }

    pub(super) fn attacks(&self) -> impl Iterator<Item = [f64; 3]> + '_ {
        self.attacks.iter().map(|arr| arr.map(f64::from_bits))
    }

    pub(super) fn between(&self) -> impl Iterator<Item = Found> + '_ {
        self.between.iter().map(|(kind, values)| {
            let [start, end, peak_db, sure] = values.map(f64::from_bits);
            Found {
                start,
                end,
                peak_db,
                sure,
                kind: match kind {
                    1 => Kind::Breath,
                    2 => Kind::Click,
                    3 => Kind::Noise,
                    _ => Kind::Silence,
                },
            }
        })
    }

    pub(crate) fn bytes(&self) -> usize {
        size_of::<Self>()
            + self.quiet.capacity() * 24
            + self.levels.capacity() * 8
            + self.attacks.capacity() * 24
            + self.between.capacity() * 40
    }

    pub(crate) fn encode(&self) -> Option<Vec<u8>> {
        serde_json::to_vec(self).ok()
    }

    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice(bytes).ok()
    }
}
