//! An instrument as numbers: what the real-time side reads.

use note_range::{Span, Strength};
use sound_layers::{Cut, Instrument, Layer, LayerSettings, MicRoute, Part, Setting};

use crate::load::Seat;

/// How every hit and every layer plays.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Plan {
    /// How late the strike itself plays, so that the earliest layer isn't
    /// in the past.
    pub lead: u32,
    pub hits: Vec<HitPlan>,
    /// By seat.
    pub layers: Vec<Option<LayerPlan>>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct HitPlan {
    pub low_key: u8,
    pub high_key: u8,
    pub cut: Cut,
    pub strength: Strength,
    /// The seats of all its part's layers: what it cuts.
    pub of_part: Vec<usize>,
    /// The layers it plays: the seat, and which of the layer's sounds.
    pub sounds: Vec<(usize, u16)>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct LayerPlan {
    /// Frames after the strike, before it when below 0.
    pub shift: i32,
    pub skip_seconds: f64,
    /// Frames in full, and frames to fade.
    pub end: Option<(usize, usize)>,
    pub tune_semitones: f32,
    pub low_cut_hz: Option<f64>,
    pub high_cut_hz: Option<f64>,
    pub strengths: Span,
    pub keys: Span,
    /// By the sound's mics.
    pub mics: Vec<MicPlan>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MicPlan {
    /// Left and right.
    pub gain: [f32; 2],
    pub output: usize,
}

impl Plan {
    /// `instrument` at `rate` frames a second, its layers where `seats` says.
    /// A layer without a seat has no sound to play.
    pub(crate) fn of(instrument: &Instrument, seats: &[Option<Seat>], rate: f64) -> Plan {
        let seat_of = |layer: &Layer| {
            seats
                .iter()
                .position(|seat| seat.as_ref().is_some_and(|seat| seat.layer == layer.id))
        };
        let mut plan = Plan {
            lead: lead(instrument, rate),
            hits: Vec::new(),
            layers: seats.iter().map(|_| None).collect(),
        };
        for part in &instrument.parts {
            let layers: Vec<(usize, &Layer)> = part.layers.iter().filter_map(|layer| Some((seat_of(layer)?, layer))).collect();
            for &(at, layer) in &layers {
                let mics = seats[at].as_ref().map_or(&[][..], |seat| &seat.mics);
                plan.layers[at] = Some(LayerPlan::of(instrument, part, layer, mics, rate));
            }
            plan.hits.extend((0u16..).zip(&part.hits).map(|(sound, hit)| {
                HitPlan {
                    low_key: hit.low_key,
                    high_key: hit.high_key,
                    cut: hit.cut,
                    strength: part.strength,
                    of_part: layers.iter().map(|&(at, _)| at).collect(),
                    sounds: layers
                        .iter()
                        .filter(|(_, layer)| layer.hits.has(&hit.name))
                        .map(|&(at, _)| (at, sound))
                        .collect(),
                }
            }));
        }
        plan
    }
}

/// How far ahead of the strike the earliest layer is, on or off: switching
/// one off moves nothing.
pub(crate) fn lead(instrument: &Instrument, rate: f64) -> u32 {
    let shifts = instrument
        .parts
        .iter()
        .flat_map(|part| &part.layers)
        .map(|layer| shift(&layer.settings, rate));
    shifts.min().map_or(0, |earliest| earliest.min(0).unsigned_abs())
}

fn shift(settings: &LayerSettings, rate: f64) -> i32 {
    (f64::from(settings.shift_ms) * rate / 1_000.0).round() as i32
}

impl LayerPlan {
    fn of(instrument: &Instrument, part: &Part, layer: &Layer, mics: &[String], rate: f64) -> LayerPlan {
        let settings = &layer.settings;
        let frames = |ms: f32| (f64::from(ms) * rate / 1_000.0).round().max(1.0) as usize;
        let heard = instrument.heard(part) && part.sounds(layer);
        let level = if heard {
            gain(part.level_db) * gain(settings.level_db)
        } else {
            0.0
        };
        let level = if settings.inverted { -level } else { level };
        let (part_sides, layer_sides) = (balance(part.pan), balance(settings.pan));
        let sides = [part_sides[0] * layer_sides[0], part_sides[1] * layer_sides[1]];
        let mic = |name: &String| {
            let route = part.mics.iter().find(|route| route.mic.eq_ignore_ascii_case(name));
            let (mic, output) = route.map_or((1.0, 0), |route| (mic_gain(route), usize::from(route.output)));
            MicPlan {
                gain: sides.map(|side| side * level * mic),
                output,
            }
        };
        LayerPlan {
            shift: shift(settings, rate),
            skip_seconds: f64::from(settings.start_ms) / 1_000.0,
            end: settings.length.map(|length| (frames(length.full_ms), frames(length.fade_ms))),
            tune_semitones: settings.tune_semitones,
            low_cut_hz: settings.low_cut_hz.map(f64::from),
            high_cut_hz: settings.high_cut_hz.map(f64::from),
            strengths: settings.strengths,
            keys: settings.keys,
            mics: mics.iter().map(mic).collect(),
        }
    }
}

fn mic_gain(route: &MicRoute) -> f32 {
    if route.on { gain(route.level_db) } else { 0.0 }
}

/// A level as a factor: the lowest there is is silence.
fn gain(db: f32) -> f32 {
    if db <= Setting::Level.range().0 {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

/// The far side turned down, the near one left: 1 on both in the middle.
fn balance(pan: f32) -> [f32; 2] {
    [(1.0 - pan).min(1.0), (1.0 + pan).min(1.0)]
}
