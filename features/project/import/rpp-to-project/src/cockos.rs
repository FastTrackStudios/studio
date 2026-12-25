//! REAPER's own ReaEQ, ReaComp, ReaGate and ReaVerbate as Studio's EQ,
//! compressor, gate and reverb. No host outside REAPER loads them, so
//! they're always converted, and their original goes along
//! ([`rpp::original`]) for an export to give REAPER back.
//!
//! Every order, code and curve here was measured on REAPER 7.86's renders.
//! What it plays when it refuses a saved state is its defaults, so that is
//! what such a state becomes.

use curve::Point;
use rpp::{
    FxPlugin, PluginType,
    original::{Original, digest},
    plugin_state::SavedState,
};

pub(super) use lanes::Curve;
use lanes::lanes;

mod lanes;

type Values = Vec<(String, f64)>;

/// What every state but ReaEQ's starts with; without it REAPER refuses it.
const SENTINEL: [u8; 8] = [0xef, 0xbe, 0xad, 0xde, 0x0d, 0xf0, 0xad, 0xde];

/// Which of REAPER's an effect is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stock {
    Equalizer,
    Compressor,
    Gate,
    Reverb,
}

/// One converted.
pub(super) struct Converted {
    pub(super) values: Values,
    /// What it can only come near to.
    pub(super) near: Option<String>,
    /// Its block's state: the original.
    pub(super) state: String,
    /// Whether its detector hears the track's channels 3 and 4.
    pub(super) keyed: bool,
    /// Its envelopes, each on one of Studio's parameters by its number.
    pub(super) lanes: Vec<Lane>,
    /// The parameters it has envelopes on that Studio's has none like: held
    /// where they start, or not even that.
    pub(super) held: Vec<String>,
    pub(super) left: Vec<String>,
}

/// An envelope on one of Studio's parameters.
pub(super) struct Lane {
    pub(super) index: u32,
    pub(super) points: Vec<Point>,
    /// One REAPER has switched off.
    pub(super) bypassed: bool,
}

impl Stock {
    /// Which `plugin` is, by its id or its file (`reaeq.vst.dylib`, `reaeq.dll`).
    pub(super) fn of(plugin: &FxPlugin) -> Option<Self> {
        if plugin.plugin_type != PluginType::Vst {
            return None;
        }
        let tail = plugin.header_extra.as_ref().map_or("", |header| header.tail.trim_start());
        let file = plugin.file.rsplit(['/', '\\']).next().unwrap_or_default().to_ascii_lowercase();
        [
            (Self::Equalizer, "1919247729<", "reaeq."),
            (Self::Compressor, "1919247213<", "reacomp."),
            (Self::Gate, "1919248244<", "reagate."),
            (Self::Reverb, "1920361016<", "reaverbate."),
        ]
        .into_iter()
        .find_map(|(stock, id, name)| (tail.starts_with(id) || file.starts_with(name)).then_some(stock))
    }

    pub(super) const fn effect(self) -> &'static str {
        match self {
            Self::Equalizer => "fts:eq",
            Self::Compressor => "fts:comp",
            Self::Gate => "fts:gate",
            Self::Reverb => "fts:reverb",
        }
    }

    pub(super) const fn shown(self) -> &'static str {
        match self {
            Self::Equalizer => "Studio EQ",
            Self::Compressor => "Studio Compressor",
            Self::Gate => "Studio Gate",
            Self::Reverb => "Studio Reverb",
        }
    }

    fn parameters(self) -> Vec<parameters::Parameter> {
        match self {
            Self::Equalizer => eq::parameters(),
            Self::Compressor => comp::parameters(),
            Self::Gate => gate::parameters(),
            Self::Reverb => reverb::parameters(),
        }
    }

    /// `plugin` (this one) as Studio's values, with `curves` (its envelopes
    /// but its bypass, their items on the project's `pools`); why not, when
    /// it stays REAPER's.
    pub(super) fn convert(self, plugin: &FxPlugin, curves: &[Curve], pools: &[automation::Pool]) -> Result<Converted, &'static str> {
        if plugin.parallel {
            return Err("it runs in parallel with the effect before it");
        }
        let state = match plugin.saved_state() {
            Some(SavedState::Vst2(state)) => state,
            _ if plugin.state_data.is_empty() => Vec::new(),
            _ => return Err("its saved state could not be read"),
        };
        let mut settings = Settings::read(self, &state)?;
        let (off, on): (Vec<&Curve>, Vec<&Curve>) = curves.iter().partition(|curve| curve.envelope.bypassed);
        let (moving, still): (Vec<&Curve>, Vec<&Curve>) = on.into_iter().partition(|curve| settings.moves(curve.index));
        let (held, left): (Vec<&Curve>, Vec<&Curve>) = still.into_iter().partition(|curve| settings.has(curve.index));
        for curve in &held {
            if let Some(first) = curve.first() {
                settings.set(curve.index, first);
            }
        }
        settings.moving = !curves.is_empty();
        let parameters = self.parameters();
        let mut near = Vec::new();
        let values = settings.studio(&parameters, &mut near)?;
        let mut lanes: Vec<Lane> = lanes(&settings, &moving, &parameters, &values, &mut near)?
            .into_iter()
            .map(|(index, points)| Lane {
                index,
                points,
                bypassed: false,
            })
            .collect();
        // One that's off is there to be switched on, unless another moves
        // the same: a parameter has one envelope.
        for curve in off.into_iter().filter(|curve| settings.moves(curve.index)) {
            for (index, points) in self::lanes::lanes(&settings, &[curve], &parameters, &values, &mut Vec::new())? {
                if !lanes.iter().any(|lane| lane.index == index) {
                    lanes.push(Lane {
                        index,
                        points,
                        bypassed: true,
                    });
                }
            }
        }
        let numbers = |point: &Point| [point.at, point.value, f64::from(point.shape.to_reaper()), point.tension];
        let digests = lanes
            .iter()
            .map(|lane| (lane.index, digest(!lane.bypassed, lane.points.iter().map(numbers))))
            .collect();
        let kept = || {
            plugin
                .param_envelopes
                .iter()
                .filter(|envelope| !crate::carry::is_bypass(&envelope.param))
        };
        let played = kept()
            .flat_map(|envelope| &envelope.automation_items)
            .filter_map(|item| {
                let pool = pools
                    .iter()
                    .find(|pool| i64::try_from(pool.id.0) == Ok(i64::from(item.pool_index)))?;
                let points = pool.points.iter().map(numbers).chain([[pool.length, 0.0, 0.0, 0.0]]);
                Some((pool.id.0, digest(true, points)))
            })
            .collect();
        let state = Original::of(plugin, self.shown(), &values)
            .with_envelopes(kept(), digests, played)
            .text();
        let names = |curves: Vec<&Curve>| curves.iter().map(|curve| curve.name.clone()).collect();
        Ok(Converted {
            values,
            near: (!near.is_empty()).then(|| near.join("; ")),
            state,
            keyed: settings.keyed(),
            lanes,
            held: names(held),
            left: names(left),
        })
    }
}

/// An effect's settings as REAPER holds them, by its parameters' numbers.
#[derive(Debug, Clone)]
struct Settings {
    stock: Stock,
    /// ReaEQ's in Hz, amplitude and octaves, three a band and its gain last;
    /// the others' as they're saved.
    numbers: Vec<f64>,
    /// ReaEQ's bands: each its type, and whether it's on.
    bands: Vec<(u32, bool)>,
    /// Whether it has envelopes: what's switched and shared out by its
    /// numbers is then laid out so that they only have to be moved.
    moving: bool,
}

impl Settings {
    fn read(stock: Stock, state: &[u8]) -> Result<Self, &'static str> {
        let (numbers, bands) = match stock {
            Stock::Equalizer => equalizer(state)?,
            Stock::Compressor => (floats(state, NEW_COMPRESSOR)?.into(), Vec::new()),
            Stock::Gate => (floats(state, NEW_GATE)?.into(), Vec::new()),
            Stock::Reverb => (floats(state, NEW_REVERB)?.into(), Vec::new()),
        };
        Ok(Self {
            stock,
            numbers,
            bands,
            moving: false,
        })
    }

    /// Set parameter `index` to `value`, in the units its envelope has.
    fn set(&mut self, index: u32, value: f64) {
        let bands = 3 * self.bands.len();
        let Some(number) = self.numbers.get_mut(index as usize).filter(|_| value.is_finite()) else {
            return;
        };
        *number = match self.stock {
            Stock::Equalizer if (index as usize) < bands => match index % 3 {
                0 => 20.0 + 59.95 * (401f64.powf(value) - 1.0),
                _ => 4.0 * value,
            },
            _ => value,
        };
    }

    /// Whether parameter `index` is one of the state's: REAPER's own (its
    /// wet, its delta) come after them, and a ReaEQ with no bands plays a new
    /// one's, which aren't here.
    fn has(&self, index: u32) -> bool {
        (index as usize) < self.numbers.len() && !(self.stock == Stock::Equalizer && self.bands.is_empty())
    }

    /// Whether Studio's effect follows parameter `index` as it moves: one
    /// it has nothing for, or that moves its latency, is held.
    fn moves(&self, index: u32) -> bool {
        match self.stock {
            Stock::Equalizer => self.has(index),
            Stock::Compressor => matches!(index, 0..=3 | 6 | 7 | 10 | 11 | 13..=15),
            Stock::Gate => matches!(index, 0..=2 | 4 | 9 | 10 | 12 | 14),
            Stock::Reverb => index < 8,
        }
    }

    /// Studio's values, each held in its range.
    fn studio(&self, parameters: &[parameters::Parameter], near: &mut Vec<&'static str>) -> Result<Values, &'static str> {
        const FULL: &str = "a state is read whole";
        let mut values = match self.stock {
            Stock::Equalizer => bands(&self.bands, &self.numbers)?,
            Stock::Compressor => compressor(self.numbers[..].try_into().expect(FULL), near),
            Stock::Gate => gate(self.numbers[..].try_into().expect(FULL), near)?,
            Stock::Reverb => reverberation(self.numbers[..].try_into().expect(FULL), self.moving, near)?,
        };
        if hold(parameters, &mut values) {
            say(near, "a setting past Studio's range is held at its end");
        }
        Ok(values)
    }

    fn detector(&self) -> Detector {
        match self.stock {
            Stock::Compressor => Detector::of(self.numbers[8]),
            Stock::Gate => Detector::of(self.numbers[7]),
            Stock::Equalizer | Stock::Reverb => Detector::Main,
        }
    }

    fn keyed(&self) -> bool {
        self.detector() == Detector::Key
    }
}

/// What a detector hears.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Detector {
    Main,
    /// Channels 3 and 4, or one of them.
    Key,
    Other,
}

impl Detector {
    fn of(input: f64) -> Self {
        match (input * 1084.0).round() as i64 {
            0 => Self::Main,
            2 | 1026 | 1027 => Self::Key,
            _ => Self::Other,
        }
    }

    /// What of `input` isn't followed.
    fn near(input: f64, near: &mut Vec<&'static str>) {
        match (input * 1084.0).round() as i64 {
            0 | 2 => {}
            1026 | 1027 => say(near, "its detector hears both sides of its key"),
            _ => say(near, "its detector hears both sides of its own input"),
        }
    }
}

/// Say `what` once.
fn say(near: &mut Vec<&'static str>, what: &'static str) {
    if !near.contains(&what) {
        near.push(what);
    }
}

/// Whether `plugin` is one of REAPER's own with no [`Stock`] here: no other
/// host loads it.
pub(super) fn is_reapers(plugin: &FxPlugin) -> bool {
    const OTHERS: [&str; 18] = [
        "reacast.",
        "reacontrolmidi.",
        "readelay.",
        "reafir.",
        "reainsert.",
        "realimit.",
        "reaninjam.",
        "reapitch.",
        "reasamplomatic",
        "reastream.",
        "reasurround",
        "reasynth.",
        "reasyndr.",
        "reatune.",
        "reaverb.",
        "reavocode.",
        "reavoice.",
        "reaxcomp.",
    ];
    let file = plugin.file.rsplit(['/', '\\']).next().unwrap_or_default().to_ascii_lowercase();
    plugin.plugin_type == PluginType::Vst && OTHERS.iter().any(|name| file.starts_with(name))
}

/// Holds every value in its parameter's range; whether one wasn't.
fn hold(parameters: &[parameters::Parameter], values: &mut Values) -> bool {
    let mut held = false;
    for (name, value) in values {
        let id = parameters::ParameterId::name(name.as_str());
        let Some(parameter) = parameters.iter().find(|parameter| parameter.id == id) else {
            continue;
        };
        let plain = parameter.clamp(*value);
        held |= (*value - plain).abs() > 1e-6 * plain.abs().max(1.0);
        *value = plain;
    }
    held
}

/// An amplitude in dB, nothing being -150 (as REAPER shows it).
fn decibels(amplitude: f64) -> f64 {
    20.0 * amplitude.max(10f64.powf(-7.5)).log10()
}

/// A state's floats over `defaults` (REAPER reads as many as there are),
/// or the defaults for a state REAPER refuses.
fn floats<const N: usize>(state: &[u8], defaults: [f64; N]) -> Result<[f64; N], &'static str> {
    let mut values = defaults;
    if let Some(saved) = state.strip_prefix(&SENTINEL) {
        for (value, word) in values.iter_mut().zip(saved.as_chunks::<4>().0) {
            *value = f64::from(f32::from_le_bytes(*word));
        }
    }
    values
        .iter()
        .all(|value| value.is_finite())
        .then_some(values)
        .ok_or("its saved state isn't numbers")
}

/// ReaEQ's bands and its gain: a version, the bands' count, each band's
/// type, switch, frequency, gain, width in octaves and a byte more, then
/// two words and the gain.
fn equalizer(state: &[u8]) -> Result<(Vec<f64>, Vec<(u32, bool)>), &'static str> {
    const BAND: usize = 33;
    let word = |at: usize| Some(u32::from_le_bytes(state.get(at..at + 4)?.try_into().ok()?));
    let number = |at: usize| Some(f64::from_le_bytes(state.get(at..at + 8)?.try_into().ok()?));
    if word(0).is_some_and(|version| version != 0x21) {
        return Err("its saved state is of a version REAPER 7 doesn't play");
    }
    let count = word(4).unwrap_or(0) as usize;
    if count > eq::BANDS {
        return Err("it has more bands than Studio's EQ");
    }
    // Fewer bytes than bands: REAPER plays a new ReaEQ, which is flat.
    let count = if state.len() < 8 + BAND * count { 0 } else { count };
    let (mut numbers, mut bands) = (Vec::new(), Vec::new());
    for at in (0..count).map(|band| 8 + BAND * band) {
        let (Some(kind), Some(on)) = (word(at), word(at + 4)) else { break };
        bands.push((kind, on != 0));
        numbers.extend([8, 16, 24].map(|field| number(at + field).unwrap_or(f64::NAN)));
    }
    if !numbers.iter().all(|value| value.is_finite()) {
        return Err("its saved state isn't numbers");
    }
    let gain = number(8 + BAND * count + 8).filter(|gain| count > 0 && gain.is_finite());
    numbers.push(gain.unwrap_or(1.0));
    Ok((numbers, bands))
}

/// ReaEQ's `bands` with their `numbers` (three a band, and its gain) as Studio's.
fn bands(bands: &[(u32, bool)], numbers: &[f64]) -> Result<Values, &'static str> {
    use eq::id;
    if bands.iter().filter(|(kind, on)| *kind == 10 && *on).count() > 1 {
        return Err("its parallel band-passes add up, and Studio's EQ runs its bands in a row");
    }
    let mut values = Vec::new();
    for band in 0..eq::BANDS {
        let mut set = |key, value| values.push((eq::band_id(key, band), value));
        let (Some((kind, on)), Some([hertz, gain, octaves])) = (bands.get(band), numbers.get(3 * band..3 * band + 3)) else {
            set(id::BAND_ON, 0.0);
            continue;
        };
        let (shape, gain, q) = band_shape(*kind, *gain, *octaves).ok_or("one of its bands is of a type not known")?;
        set(id::BAND_ON, f64::from(u8::from(*on)));
        set(id::BAND_SHAPE, shape);
        set(id::BAND_FREQ, *hertz);
        set(id::BAND_GAIN, gain);
        set(id::BAND_Q, q);
        set(id::BAND_SLOPE, 2.0);
    }
    let gain = numbers.last().copied().unwrap_or(1.0);
    values.push((id::OUTPUT.to_owned(), decibels(gain)));
    Ok(values)
}

/// A ReaEQ band's shape, gain and Q in Studio's EQ. ReaEQ's filters are the
/// RBJ cookbook's; Studio's Q is twice theirs, and its shelves' is a power
/// of it.
fn band_shape(kind: u32, gain: f64, octaves: f64) -> Option<(f64, f64, f64)> {
    let q = 1.0 / (2.0 * (core::f64::consts::LN_2 / 2.0 * octaves.max(0.001)).sinh());
    let root = gain.max(1e-6).sqrt();
    let shelf = || {
        // The cookbook's shelf slope, which ReaEQ holds at 1.2 at most.
        let slope = 1.0 / octaves.max(0.9142).powi(2);
        let q = 1.0 / ((root + 1.0 / root) * (1.0 / slope - 1.0) + 2.0).max(1e-9).sqrt();
        (eq::Q_SCALE * (q * eq::Q_SCALE).powf(10.644 / 5.0)).max(0.025 * eq::Q_SCALE)
    };
    let gain = decibels(gain);
    Some(match kind {
        0 => (1.0, gain, shelf()),
        1 => (2.0, gain, shelf()),
        // An older bell, its width kept at half its gain.
        2 => (0.0, gain, 2.0 * q / root),
        3 => (4.0, 0.0, 2.0 * q),
        4 => (3.0, 0.0, 2.0 * q),
        5 => (9.0, 0.0, 2.0 * q),
        6 => (5.0, 0.0, 2.0 * q),
        7 | 10 => (6.0, 0.0, 2.0 * q),
        8 | 9 => (0.0, gain, 2.0 * q),
        _ => return None,
    })
}

/// A new ReaComp: 0 dB, 4:1, 3 and 100 ms, 5 ms RMS.
const NEW_COMPRESSOR: [f64; 18] = [
    1.0,
    3.0 / 99.0,
    0.006,
    0.02,
    0.0,
    0.0,
    1.0,
    0.0,
    0.0,
    0.0,
    0.0,
    1.0,
    0.0,
    0.05,
    0.0,
    0.0,
    0.0,
    0.25,
];

fn compressor(numbers: [f64; 18], near: &mut Vec<&'static str>) -> Values {
    use comp::id;
    let [
        threshold,
        ratio,
        attack,
        release,
        ahead,
        _,
        low_pass,
        high_pass,
        input,
        listen,
        dry,
        wet,
        preview,
        rms,
        knee,
        makeup,
        auto_release,
        curve,
    ] = numbers;
    Detector::near(input, near);
    if listen > 1e-4 {
        say(near, "it plays its track, not the input it's set to");
    }
    if preview > 0.5 {
        say(near, "it plays its track, not its detector");
    }
    if auto_release > 0.5 {
        say(near, "its auto release is a plain release");
    }
    if ahead * 250.0 > comp::MAX_LOOKAHEAD_MS {
        say(near, "its pre-comp is shorter");
    }
    let threshold = decibels(threshold);
    let ratio = 1.0 + 99.0 * ratio;
    // Studio's threshold ends at -60 and 0 dB; its detector's level does the rest.
    let held = threshold.clamp(-60.0, 0.0);
    // ReaComp's auto make-up: half of what a 0 dB peak loses.
    let makeup = if makeup > 0.5 {
        -threshold * (1.0 - 1.0 / ratio) / 2.0
    } else {
        0.0
    };
    // Its knee is this wide on each side; Studio's is softer over its width.
    // A new ReaComp bends in dB, one with the old curve in amplitude.
    let bend = if (0.1..0.9).contains(&curve) { 2.5 } else { 1.75 };
    let (low_pass, high_pass) = (low_pass * 20_000.0, high_pass * 20_000.0);
    [
        (id::STYLE, 0.0),
        (id::SC_SOURCE, f64::from(u8::from(Detector::of(input) == Detector::Key))),
        (id::THRESHOLD, held),
        (id::SC_LEVEL, held - threshold.max(-96.0)),
        (id::RATIO, ratio),
        // ReaComp smooths the level, Studio the gain in dB: these come nearest.
        (id::ATTACK, (attack * 500.0 * 0.55).max(comp::MIN_ATTACK_MS)),
        (id::RELEASE, (release * 5000.0 * 2.0).max(comp::MIN_RELEASE_MS)),
        (id::KNEE, knee * 24.0 * bend),
        (id::RMS_MIX, f64::from(u8::from(rms > 0.0))),
        (id::LOOKAHEAD, (ahead * 250.0).min(comp::MAX_LOOKAHEAD_MS)),
        (id::MAKEUP, (decibels(wet) + makeup).max(-36.0)),
        (id::MIX, 1.0),
        (id::DRY_GAIN, decibels(dry).max(comp::DRY_OFF_DB)),
        // 20 Hz is off for both.
        (id::SIDECHAIN_HIGH_PASS, high_pass.max(20.0)),
        (id::SIDECHAIN_LOW_PASS, if low_pass >= 19_999.0 { 20.0 } else { low_pass.max(20.0) }),
        (id::AUTO_MAKEUP, 0.0),
        (id::RANGE, 60.0),
    ]
    .map(|(key, value)| (key.to_owned(), value))
    .into()
}

/// A new ReaGate: open whatever it hears (its threshold at nothing), 3 and
/// 100 ms, its detector's filters off, wet alone.
const NEW_GATE: [f64; 21] = [
    0.0,
    0.006,
    0.02,
    0.0,
    0.0,
    1.0,
    0.0,
    0.0,
    0.0,
    0.0,
    1.0,
    0.0,
    1.0,
    0.0,
    0.0,
    0.0,
    69.0 / 127.0,
    0.0,
    0.0,
    0.0,
    0.0,
];

/// ReaGate as Studio's gate, Classic.
fn gate(numbers: [f64; 21], near: &mut Vec<&'static str>) -> Result<Values, &'static str> {
    use gate::id;
    let [
        threshold,
        attack,
        release,
        ahead,
        hold,
        low_pass,
        high_pass,
        input,
        listen,
        dry,
        wet,
        noise,
        hysteresis,
        preview,
        rms,
        midi,
        _,
        _,
        invert,
        _,
        _,
    ] = numbers;
    if invert > 0.5 {
        return Err("it plays what its gate shuts out");
    }
    Detector::near(input, near);
    let wide_open = threshold <= 1e-6;
    let hysteresis = -20.0 * hysteresis.max(1e-7).log10();
    let level = decibels(dry + wet);
    for (is, what) in [
        (listen > 1e-4, "it plays its track, not the input it's set to"),
        (preview > 0.5, "it plays its track, not its detector"),
        (ahead > 1e-4, "it opens without its pre-open"),
        (low_pass < 0.9999 || high_pass > 1e-4, "its detector's filters are left out"),
        (rms > 1e-4, "its detector hears peaks, not RMS"),
        (noise > 1e-7, "it adds no noise"),
        (midi > 0.5, "it sends no MIDI"),
        (level.abs() > 0.1, "its output isn't turned up or down"),
        (!(-0.01..=12.01).contains(&hysteresis), "its hysteresis is held at 0 to 12 dB"),
    ] {
        if is && !(wide_open && what.contains("detector's")) {
            say(near, what);
        }
    }
    // Shut, it plays its dry; open, both.
    let shut = if dry > 1e-6 {
        (20.0 * ((dry + wet) / dry).log10()).clamp(0.0, 90.0)
    } else {
        90.0
    };
    let (attack, release) = (attack * 500.0, release * 5000.0);
    Ok([
        (id::STYLE, 0.0),
        (id::KEY, f64::from(u8::from(Detector::of(input) == Detector::Key))),
        // On drums an RMS detector reads about this much under the peak.
        (id::THRESHOLD, (decibels(threshold) + if rms > 1e-4 { 6.0 } else { 0.0 }).max(-70.0)),
        // Studio's gate moves along a curve, ReaGate in a straight line:
        // these come nearest.
        (id::ATTACK, (attack * 0.5).max(0.01)),
        (id::RELEASE, (release * 0.8).max(5.0)),
        // ReaGate opens the whole way before it holds.
        (id::HOLD, hold * 1000.0 + attack),
        (id::RANGE, if wide_open { 0.0 } else { shut }),
        (id::HYSTERESIS, hysteresis.clamp(0.0, 12.0)),
    ]
    .map(|(key, value)| (key.to_owned(), value))
    .into())
}

/// A new ReaVerbate: wet at half, dry whole.
const NEW_REVERB: [f64; 8] = [0.500_034_5, 1.0, 0.294_117_65, 0.5, 1.0, 0.0, 1.0, 0.0];

/// How much louder Studio's Freeverb is than ReaVerbate, dB, both wet only.
const LOUDER_DB: f64 = 2.32;

/// ReaVerbate is Freeverb, as Studio's `freeverb` profile is, its comb
/// feedback running from 0.33 to 0.98 over the room size. `moving`: its
/// filters have their bands while they're off, and its mix is a whole wet's
/// whatever the wet is, which its level alone then follows.
fn reverberation(numbers: [f64; 8], moving: bool, near: &mut Vec<&'static str>) -> Result<Values, &'static str> {
    use reverb::id;
    let [wet, dry, room, damping, width, delay, low_pass, high_pass] = numbers;
    let width = 2.0 * width - 1.0;
    if width < 0.0 {
        say(near, "its sides aren't swapped");
    }
    let (wet, dry) = (wet.max(0.0), dry.max(0.0));
    if dry > 1.0 {
        say(near, "it plays quieter, by what its dry is over 0 dB");
    }
    let (wet, dry) = (wet / dry.max(1.0), dry.min(1.0));
    let (decay, rate) = decay(room);
    let profile = reverb::profiles::profile_index("freeverb").ok_or("Studio has no Freeverb")?;
    let mut values: Values = [
        (id::PROFILE, profile as f64),
        (id::DECAY_MODE, 0.0),
        (id::DECAY, decay),
        (id::DECAY_RATE_ALL, rate),
        (id::SIZE, room),
        (id::DAMPING, damping),
        (id::WIDTH, width.abs()),
        (id::PREDELAY_SYNC, 0.0),
        (id::PREDELAY, delay * 500.0),
        (id::MODULATION, 0.0),
        (id::TONE, 0.5),
    ]
    .map(|(key, value)| (key.to_owned(), value))
    .into();
    let (low_pass, high_pass) = (low_pass * 20_000.0, high_pass * 20_000.0);
    let low_cut = (high_pass > 21.0).then_some(high_pass);
    let high_cut = (low_pass < 19_500.0).then_some(low_pass.max(20.0));
    let cuts = [(3.0, low_cut, high_pass.max(20.0)), (4.0, high_cut, low_pass.max(20.0))];
    // Each on a band of its own, which an envelope can turn on and off.
    for (band, (shape, cut, hertz)) in cuts.into_iter().enumerate().filter(|(_, (_, cut, _))| moving || cut.is_some()) {
        for (key, value) in [
            (id::POST_ON, f64::from(u8::from(cut.is_some()))),
            (id::POST_SHAPE, shape),
            (id::POST_FREQ, hertz),
            (id::POST_Q, 1.0),
            (id::POST_SLOPE, 1.0),
        ] {
            values.push((reverb::band_id(key, band), value));
        }
    }
    // Studio's mix turns the dry down as the wet comes up, and its wet level
    // adds 36 dB at most: a whole dry gives up a tenth of a dB.
    let whole_db = -LOUDER_DB - cut_makeup(low_cut, high_cut);
    let wet_db = decibels(wet) + whole_db;
    let loudest = if moving { wet_db.max(whole_db) } else { wet_db };
    let mix = (1.0 - dry).max(10f64.powf((loudest - reverb::MAX_WET_GAIN_DB) / 20.0)).min(1.0);
    let level = wet_db - decibels(mix);
    values.push((id::MIX.to_owned(), mix));
    // A wet under Studio's range is as good as silent.
    values.push((id::WET_GAIN.to_owned(), level.max(-reverb::MAX_WET_GAIN_DB)));
    Ok(values)
}

/// The decay and the rate at which Studio's Freeverb feeds its combs back
/// as ReaVerbate does at `room`.
fn decay(room: f64) -> (f64, f64) {
    let feedback = 0.33 + 0.65 * room;
    let size = 0.7 + 0.28 * room;
    let decay = ((feedback / size - 0.7) / 0.29).clamp(0.0, 0.95);
    let rate = (size * (0.7 + 0.29 * decay)).ln() / feedback.ln();
    (decay, rate.clamp(reverb::MIN_DECAY_RATE, reverb::MAX_DECAY_RATE))
}

/// What Studio's EQ after the tail adds back for its cuts, dB: the mean it
/// takes off over the range, which ReaVerbate's filters don't give back.
fn cut_makeup(low_cut: Option<f64>, high_cut: Option<f64>) -> f64 {
    const POINTS: usize = 24;
    let total: f64 = (0..POINTS)
        .map(|point| {
            let hertz = 20.0 * 10f64.powf(3.0 * point as f64 / (POINTS - 1) as f64);
            let below = low_cut.map_or(0.0, |cut| (40.0 * (hertz / cut).log10()).clamp(-24.0, 0.0));
            let above = high_cut.map_or(0.0, |cut| (40.0 * (cut / hertz).log10()).clamp(-24.0, 0.0));
            below + above
        })
        .sum();
    (-total / POINTS as f64).min(20.0)
}

#[cfg(test)]
mod tests;
