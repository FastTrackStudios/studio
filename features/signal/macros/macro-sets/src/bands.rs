//! An EQ's bands, as a macro moves them: a region's, the one at a place, the
//! low cut.

use std::collections::{BTreeMap, BTreeSet};

use eq::id;
use eq_regions::{Band, Bands, PROFILE, Profile, Region, Usual, ready};

use crate::Sets;
use crate::aim::{Aim, Control};
use crate::find::Found;
use crate::library::Move;
use crate::phases::LOW_CUT_SHAPE;

pub(crate) const EQ: &str = "eq";
/// How far a region goes up and down, dB.
const REGION_DB: f64 = 12.0;
/// The low cut's sweep: from nothing heard, to well into the instrument.
const LOW_CUT_FROM: f64 = 20.0;
const LOW_CUT_TO: f64 = 200.0;
const LOW_CUT_PAST: f64 = 6.0;
/// A low cut put in: 24 dB an octave.
const LOW_CUT_SLOPE: f64 = 4.0;
/// How far a place of its own reaches, in octaves each way.
const PLACE: f64 = 0.35;

/// The bands no one else may have, by EQ and band.
#[derive(Debug, Default)]
pub(crate) struct Reserved(BTreeSet<(String, usize)>);

impl Reserved {
    /// The band parameter `param` of EQ `block` is one of.
    pub fn keep(&mut self, block: &str, param: &str) {
        if let Some(band) = band_of(param) {
            self.0.insert((block.to_owned(), band));
        }
    }

    fn has(&self, block: &str, band: usize) -> bool {
        self.0.contains(&(block.to_owned(), band))
    }
}

/// Which band (from 0) `param` is of, by its number at the end.
pub(crate) fn band_of(param: &str) -> Option<usize> {
    let (name, number) = param.rsplit_once('_')?;
    let number: usize = number.parse().ok()?;
    (eq::BAND_IDS.contains(&name) && (1..=eq::BANDS).contains(&number)).then(|| number - 1)
}

/// An EQ read once, by its parameters' own names.
struct Read<'a> {
    found: Found<'a>,
    values: BTreeMap<String, f64>,
}

impl Read<'_> {
    fn value(&self, id: &str, band: usize) -> f64 {
        self.values.get(&eq::band_id(id, band)).copied().unwrap_or_default()
    }

    fn is_used(&self, band: usize) -> bool {
        self.value(id::BAND_ON, band) > 0.5
    }

    /// A band nobody uses, and that comes on without a sound.
    fn free(&self, reserved: &Reserved) -> Option<usize> {
        let block = &self.found.block.id;
        (0..eq::BANDS).find(|band| !self.is_used(*band) && self.value(id::BAND_GAIN, *band) == 0.0 && !reserved.has(block, *band))
    }
}

impl Sets {
    fn read<'a>(&self, found: Found<'a>) -> Read<'a> {
        let parameters = self.parameters.get(EQ).into_iter().flatten();
        let values = parameters.filter_map(|parameter| {
            let id = signal::parameter_key(&parameter.id);
            let value = self.value(found.block, &id)?;
            Some((id, value))
        });
        Read {
            values: values.collect(),
            found,
        }
    }

    /// The instrument an EQ among `eqs` was set for, by its id.
    pub(crate) fn chosen_profile<'a>(eqs: &[Found<'a>]) -> Option<&'a str> {
        eqs.iter().find_map(|found| found.block.texts.get(PROFILE)).map(String::as_str)
    }

    /// `region` turned as `moved` says: its band in the first of `eqs` that
    /// has one, or else a free one, made ready for it.
    pub(crate) fn region_moved(&self, eqs: &[Found<'_>], profile: &Profile, region: &Region, moved: &Move, reserved: &mut Reserved) -> Vec<Aim> {
        self.band_moved(eqs, moved, reserved, region, |eq| {
            let texts = &eq.found.block.texts;
            let bands = Bands { values: &eq.values, texts, profile };
            match bands.of(region)? {
                Band::Existing(band) => Some(band),
                Band::Free(_) => None,
            }
        })
    }

    /// The same for the band nearest `hz`, whatever it is called.
    pub(crate) fn place_moved(&self, eqs: &[Found<'_>], hz: f64, moved: &Move, reserved: &mut Reserved) -> Vec<Aim> {
        let region = Region {
            name: String::new(),
            low: hz * 2.0_f64.powf(-PLACE),
            high: hz * 2.0_f64.powf(PLACE),
            usual: Usual::Sweet,
        };
        let octaves = |eq: &Read<'_>, band: usize| (eq.value(id::BAND_FREQ, band) / hz).log2().abs();
        self.band_moved(eqs, moved, reserved, &region, |eq| {
            let near = (0..eq::BANDS).filter(|band| eq.is_used(*band) && octaves(eq, *band) <= PLACE);
            let bells = near.filter(|band| eq.value(id::BAND_SHAPE, *band) < 0.5);
            bells.min_by(|a, b| octaves(eq, *a).total_cmp(&octaves(eq, *b)))
        })
    }

    fn band_moved(
        &self,
        eqs: &[Found<'_>],
        moved: &Move,
        reserved: &mut Reserved,
        region: &Region,
        existing: impl Fn(&Read<'_>) -> Option<usize>,
    ) -> Vec<Aim> {
        let read: Vec<Read<'_>> = eqs.iter().map(|found| self.read(*found)).collect();
        let there = read.iter().find_map(|eq| Some((eq, existing(eq)?)));
        if let Some((eq, band)) = there {
            let param = eq::band_id(&moved.param, band);
            return self.control(&eq.found, &param).and_then(|control| control.moved(moved)).into_iter().collect();
        }
        let free = read.iter().find_map(|eq| Some((eq, eq.free(reserved)?)));
        let Some((eq, band)) = free else { return Vec::new() };
        reserved.keep(&eq.found.block.id, &eq::band_id(id::BAND_ON, band));
        self.made_ready(&eq.found, band, ready(region, band), |control| control.moved(moved), &moved.param)
    }

    /// `band`, not in use, switched to `values` with the first turn; `moved`
    /// is what the knob does to its parameter `param`, which comes first.
    fn made_ready(
        &self,
        eq: &Found<'_>,
        band: usize,
        values: Vec<(String, f64)>,
        moved: impl Fn(Control) -> Option<Aim>,
        param: &str,
    ) -> Vec<Aim> {
        let param = eq::band_id(param, band);
        let turned = self.control(eq, &param).and_then(moved);
        let constants = values.into_iter().filter(|(id, _)| *id != param);
        let constants = constants.filter_map(|(id, value)| Some(self.control(eq, &id)?.switched(value)));
        // (None of it without what the knob does.)
        turned.map(|turned| std::iter::once(turned).chain(constants).collect()).unwrap_or_default()
    }

    /// The low cut of the first of `eqs` that has one, or else a free band
    /// that becomes one.
    pub(crate) fn low_cut_moved(&self, eqs: &[Found<'_>], profile: &Profile, reserved: &mut Reserved) -> Vec<Aim> {
        let read: Vec<Read<'_>> = eqs.iter().map(|found| self.read(*found)).collect();
        let to = profile.low_cut.map_or(LOW_CUT_TO, |hz| hz * LOW_CUT_PAST);
        let is_low_cut = |eq: &Read<'_>, band: usize| eq.is_used(band) && eq.value(id::BAND_SHAPE, band).round() == LOW_CUT_SHAPE as f64;
        let there = read.iter().find_map(|eq| Some((eq, (0..eq::BANDS).find(|band| is_low_cut(eq, *band))?)));
        if let Some((eq, band)) = there {
            let control = self.control(&eq.found, &eq::band_id(id::BAND_FREQ, band));
            let moved = control.and_then(|control| {
                let to = to.max(control.now * 2.0);
                control.between([LOW_CUT_FROM, to], true)
            });
            return moved.into_iter().collect();
        }
        let free = read.iter().find_map(|eq| Some((eq, eq.free(reserved)?)));
        let Some((eq, band)) = free else { return Vec::new() };
        reserved.keep(&eq.found.block.id, &eq::band_id(id::BAND_ON, band));
        let values = [
            (id::BAND_ON, 1.0),
            (id::BAND_SHAPE, LOW_CUT_SHAPE as f64),
            (id::BAND_SLOPE, LOW_CUT_SLOPE),
            (id::BAND_PLACEMENT, 0.0),
            (id::BAND_DYN_RANGE, 0.0),
            (id::BAND_BYPASS, 0.0),
        ];
        let values = values.map(|(id, value)| (eq::band_id(id, band), value)).to_vec();
        let sweep = |control: Control| {
            let mut aim = control.between([LOW_CUT_FROM, to], true)?.apart();
            aim.place = 0.0;
            Some(aim)
        };
        self.made_ready(&eq.found, band, values, sweep, id::BAND_FREQ)
    }
}

/// How a region of the set is turned: as far up as down, flat in the middle.
pub(crate) fn whole_region() -> Move {
    Move {
        param: id::BAND_GAIN.to_owned(),
        to: vec![-REGION_DB, REGION_DB],
        ..Move::default()
    }
}
