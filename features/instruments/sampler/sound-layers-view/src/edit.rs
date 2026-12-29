//! What a gesture does to the kit, and what the kit says, as plain
//! functions.

use note_range::Span;
use parameters::{Parameter, Unit};
use sound_layers::{
    Action, Hit, Instrument, Layer, LayerChange, LayerId, LayerSettings, LayersError, Part, PartChange, PartId, Saved, Setting, Sound,
    Source,
};

use crate::drums;

/// The kit in a block's saved state; without one, a kit with nothing in it.
pub(crate) fn read(state: Option<&str>) -> Result<Instrument, String> {
    let Some(state) = state else { return Ok(Instrument::default()) };
    let saved: Saved = serde_json::from_str(state).map_err(|_| "This block holds something that is no kit.".to_owned())?;
    saved.open().map_err(|why| format!("This kit can't be opened: {why}."))
}

/// `kit` as a block's saved state.
pub(crate) fn write(kit: &Instrument) -> String {
    serde_json::to_string(&Saved::new(kit.clone())).expect("a kit is plain data")
}

/// `kit` after all of `actions`, or as it was.
pub(crate) fn all(kit: &Instrument, actions: &[Action]) -> Result<Instrument, LayersError> {
    actions.iter().try_fold(kit.clone(), |kit, action| kit.apply(action))
}

/// Every drum the kit doesn't have yet, without sounds.
pub(crate) fn whole_kit(kit: &Instrument) -> Vec<Action> {
    let at = usize::MAX;
    drums::missing(kit).map(|drum| Action::AddPart { at, part: drum.part() }).collect()
}

/// `source` put where it's meant to go: on layer `on`, whose settings stay,
/// or as a new layer of `part`. With the layer it is on then.
pub(crate) fn put(kit: &Instrument, part: PartId, on: Option<LayerId>, source: Source) -> (Action, LayerId) {
    match on {
        Some(layer) => (Action::SwapSource { layer, source }, layer),
        None => {
            let add = Action::AddLayer {
                part,
                at: usize::MAX,
                source,
                settings: LayerSettings::default(),
            };
            (add, LayerId(kit.next_id))
        }
    }
}

/// The part played by `key` instead of the one it has. Every hit it has
/// moves along; one that would leave the keyboard keeps the part as it is.
pub(crate) fn on_key(part: &Part, key: u8) -> Option<Action> {
    let first = part.hits.first()?.low_key;
    let moved = |at: u8| {
        u8::try_from(i16::from(at) + i16::from(key) - i16::from(first))
            .ok()
            .filter(|at| *at <= note_range::TOP)
    };
    let hits: Option<Vec<Hit>> = part
        .hits
        .iter()
        .map(|hit| {
            Some(Hit {
                low_key: moved(hit.low_key)?,
                high_key: moved(hit.high_key)?,
                ..hit.clone()
            })
        })
        .collect();
    Some(Action::SetPart {
        part: part.id,
        change: PartChange::Hits(hits?),
    })
}

/// The key a click on `part` strikes.
pub(crate) fn key_of(part: &Part) -> Option<u8> {
    part.hits.first().map(|hit| hit.low_key)
}

/// How hard a click strikes: soft at the drum's top edge, hard at its
/// bottom. `down` is how far down it was, 0 to 1.
pub(crate) fn strength(down: f64) -> u8 {
    (30.0 + 97.0 * down.clamp(0.0, 1.0)).round() as u8
}

/// How hard a sound just chosen is struck to be heard.
pub(crate) const CHOSEN: u8 = 104;

/// The name of the sound a layer plays: its pack's file.
pub(crate) fn sound_name(source: &Source) -> String {
    let file = source.pack.rsplit(['/', '\\']).next().unwrap_or_default();
    file.strip_suffix(".signalpack").unwrap_or(file).replace('_', " ")
}

/// Whether `sound` is of one of `kinds`.
fn is_of(sound: &Sound, kinds: &[&str]) -> bool {
    let kind = sound.kind.to_lowercase();
    kinds.iter().any(|one| kind.contains(one))
}

/// The sounds listed: all, or only a drum's `kinds`, that have every word of
/// `find` in their name, library or kind. The kinds named first come first.
pub(crate) fn listed<'a>(sounds: &'a [Sound], kinds: Option<&[&str]>, find: &str) -> Vec<&'a Sound> {
    let words: Vec<String> = find.split_whitespace().map(str::to_lowercase).collect();
    let has = |sound: &&Sound| {
        let text = format!("{} {} {}", sound.name, sound.library, sound.kind).to_lowercase();
        words.iter().all(|word| text.contains(word))
    };
    let mut found: Vec<&Sound> = sounds
        .iter()
        .filter(has)
        .filter(|sound| kinds.is_none_or(|kinds| is_of(sound, kinds)))
        .collect();
    if let Some(kinds) = kinds {
        found.sort_by_key(|sound| kinds.iter().position(|kind| is_of(sound, &[kind])));
    }
    found
}

/// The sound after the one in `pack`, or before it, in the list and round
/// its end; the first (or the last) when it isn't listed.
pub(crate) fn beside<'a>(listed: &[&'a Sound], pack: &str, back: bool) -> Option<&'a Sound> {
    let last = listed.len().checked_sub(1)?;
    let at = listed.iter().position(|sound| sound.pack == pack);
    let to = match (at, back) {
        (None, false) => 0,
        (None, true) | (Some(0), true) => last,
        (Some(at), true) => at - 1,
        (Some(at), false) => (at + 1) % listed.len(),
    };
    Some(listed[to])
}

/// A setting on a dial or a slider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dial {
    Level,
    Tune,
    Pan,
    Start,
}

impl Dial {
    pub(crate) const OF_A_LAYER: [Dial; 4] = [Dial::Level, Dial::Tune, Dial::Pan, Dial::Start];

    /// Its range as a dial goes through it. A level goes no higher and a
    /// start no later than a hand needs; typed, neither goes further.
    pub(crate) fn parameter(self) -> Parameter {
        let (id, name, unit, (low, high)) = match self {
            Dial::Level => ("level", "Level", Unit::Decibels, (-60.0, 12.0)),
            Dial::Tune => ("tune", "Tune", Unit::Semitones, range(Setting::Tune)),
            Dial::Pan => ("pan", "Pan", Unit::Balance, range(Setting::Pan)),
            Dial::Start => ("start", "Start", Unit::Milliseconds, (0.0, 200.0)),
        };
        Parameter::new(id, name, unit, low, high, 0.0)
    }

    pub(crate) fn of_layer(self, layer: &Layer) -> f64 {
        let settings = &layer.settings;
        f64::from(match self {
            Dial::Level => settings.level_db,
            Dial::Tune => settings.tune_semitones,
            Dial::Pan => settings.pan,
            Dial::Start => settings.start_ms,
        })
    }

    pub(crate) fn turn_layer(self, layer: LayerId, value: f64) -> Action {
        let value = value as f32;
        let change = match self {
            Dial::Level => LayerChange::LevelDb(value),
            Dial::Tune => LayerChange::TuneSemitones(value),
            Dial::Pan => LayerChange::Pan(value),
            Dial::Start => LayerChange::StartMs(value),
        };
        Action::SetLayer { layer, change }
    }
}

fn range(setting: Setting) -> (f64, f64) {
    let (low, high) = setting.range();
    (low.into(), high.into())
}

/// The strengths a layer answers from and to, as its two handles show them.
pub(crate) fn ends(span: Span) -> [u8; 2] {
    [span.low.max(1), span.high]
}

/// The handle of `span` nearest to strength `at`; the upper one when both
/// are there and `at` is no lower.
pub(crate) fn nearest_end(span: Span, at: f64) -> usize {
    let [low, high] = ends(span).map(f64::from);
    usize::from((at - low).abs() > (at - high).abs() || (low == high && at >= low))
}

/// `span` with one end moved to strength `to`, never past the other. The
/// fades stay as long as there's room for them.
pub(crate) fn move_end(span: Span, end: usize, to: f64) -> Span {
    let to = to.round().clamp(1.0, f64::from(note_range::TOP)) as u8;
    let (fade_in, fade_out) = (span.full_low - span.low, span.high - span.full_high);
    let [low, high] = ends(span);
    let (low, high) = if end == 0 { (to.min(high), high) } else { (low, to.max(low)) };
    let full_low = low.saturating_add(fade_in).min(high);
    Span {
        // From the softest there is, 0 as everything has it.
        low: if low == 1 && fade_in == 0 { 0 } else { low },
        full_low: if low == 1 && fade_in == 0 { 0 } else { full_low },
        full_high: high.saturating_sub(fade_out).max(full_low),
        high,
    }
}

/// `key` as the MIDI editor writes it: 60 is C4.
pub(crate) fn key_name(key: u8) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", NAMES[usize::from(key % 12)], i16::from(key / 12) - 1)
}
