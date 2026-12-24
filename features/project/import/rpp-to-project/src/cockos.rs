//! REAPER's own ReaEQ, ReaComp and ReaVerbate as Studio's EQ, compressor
//! and reverb. No host outside REAPER loads them, so they're always
//! converted, and their original goes along ([`rpp::original`]) for an
//! export to give REAPER back.
//!
//! Every order, code and curve here was measured on REAPER 7.86's renders.
//! What it plays when it refuses a saved state is its defaults, so that is
//! what such a state becomes.

use rpp::{FxPlugin, PluginType, original::Original, plugin_state::SavedState};

type Values = Vec<(String, f64)>;

/// What ReaComp's and ReaVerbate's states start with; without it REAPER
/// refuses them.
const SENTINEL: [u8; 8] = [0xef, 0xbe, 0xad, 0xde, 0x0d, 0xf0, 0xad, 0xde];

/// Which of REAPER's three an effect is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stock {
    Equalizer,
    Compressor,
    Reverb,
}

/// One converted.
pub(super) struct Converted {
    pub(super) values: Values,
    /// What it can only come near to.
    pub(super) near: Option<String>,
    /// Its block's state: the original.
    pub(super) state: String,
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
            (Self::Reverb, "1920361016<", "reaverbate."),
        ]
        .into_iter()
        .find_map(|(stock, id, name)| (tail.starts_with(id) || file.starts_with(name)).then_some(stock))
    }

    pub(super) const fn effect(self) -> &'static str {
        match self {
            Self::Equalizer => "fts:eq",
            Self::Compressor => "fts:comp",
            Self::Reverb => "fts:reverb",
        }
    }

    pub(super) const fn shown(self) -> &'static str {
        match self {
            Self::Equalizer => "Studio EQ",
            Self::Compressor => "Studio Compressor",
            Self::Reverb => "Studio Reverb",
        }
    }

    /// `plugin` (this one) as Studio's values; why not, when it stays REAPER's.
    pub(super) fn convert(self, plugin: &FxPlugin) -> Result<Converted, &'static str> {
        if plugin.parallel {
            return Err("it runs in parallel with the effect before it");
        }
        if plugin
            .param_envelopes
            .iter()
            .any(|envelope| !super::carry::is_bypass(&envelope.param))
        {
            return Err("its parameters are automated");
        }
        let state = match plugin.saved_state() {
            Some(SavedState::Vst2(state)) => state,
            _ if plugin.state_data.is_empty() => Vec::new(),
            _ => return Err("its saved state could not be read"),
        };
        let mut near = Vec::new();
        let (parameters, mut values) = match self {
            Self::Equalizer => (eq::parameters(), equalizer(&state)?),
            Self::Compressor => (comp::parameters(), compressor(&state, &mut near)?),
            Self::Reverb => (reverb::parameters(), reverberation(&state, &mut near)?),
        };
        if hold(&parameters, &mut values) {
            near.push("a setting past Studio's range is held at its end");
        }
        let state = Original::of(plugin, self.shown(), &values).text();
        Ok(Converted {
            values,
            near: (!near.is_empty()).then(|| near.join("; ")),
            state,
        })
    }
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
fn equalizer(state: &[u8]) -> Result<Values, &'static str> {
    use eq::id;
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
    let mut values = Vec::new();
    let mut parallel = 0;
    for band in 0..eq::BANDS {
        let at = 8 + BAND * band;
        let mut set = |key, value| values.push((eq::band_id(key, band), value));
        let (true, Some(kind), Some(on)) = (band < count, word(at), word(at + 4)) else {
            set(id::BAND_ON, 0.0);
            continue;
        };
        let [hertz, gain, octaves] = [8, 16, 24].map(|field| number(at + field).unwrap_or(f64::NAN));
        if ![hertz, gain, octaves].iter().all(|value| value.is_finite()) {
            return Err("its saved state isn't numbers");
        }
        let (shape, gain, q) = band_shape(kind, gain, octaves).ok_or("one of its bands is of a type not known")?;
        parallel += u32::from(kind == 10 && on != 0);
        set(id::BAND_ON, f64::from(u8::from(on != 0)));
        set(id::BAND_SHAPE, shape);
        set(id::BAND_FREQ, hertz);
        set(id::BAND_GAIN, gain);
        set(id::BAND_Q, q);
        set(id::BAND_SLOPE, 2.0);
    }
    if parallel > 1 {
        return Err("its parallel band-passes add up, and Studio's EQ runs its bands in a row");
    }
    let gain = number(8 + BAND * count + 8)
        .filter(|gain| count > 0 && gain.is_finite())
        .unwrap_or(1.0);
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

fn compressor(state: &[u8], near: &mut Vec<&'static str>) -> Result<Values, &'static str> {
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
    ] = floats(state, NEW_COMPRESSOR)?;
    if [input, listen, preview].iter().any(|switch| *switch > 1e-4) {
        return Err("its detector hears another input, or it plays its detector");
    }
    if auto_release > 0.5 {
        near.push("its auto release is a plain release");
    }
    if ahead * 250.0 > comp::MAX_LOOKAHEAD_MS {
        near.push("its pre-comp is shorter");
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
    Ok([
        (id::STYLE, 0.0),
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
    .into())
}

/// A new ReaVerbate: wet at half, dry whole.
const NEW_REVERB: [f64; 8] = [0.500_034_5, 1.0, 0.294_117_65, 0.5, 1.0, 0.0, 1.0, 0.0];

/// How much louder Studio's Freeverb is than ReaVerbate, dB, both wet only.
const LOUDER_DB: f64 = 2.32;

/// ReaVerbate is Freeverb, as Studio's `freeverb` profile is, its comb
/// feedback running from 0.33 to 0.98 over the room size.
fn reverberation(state: &[u8], near: &mut Vec<&'static str>) -> Result<Values, &'static str> {
    use reverb::id;
    let [wet, dry, room, damping, width, delay, low_pass, high_pass] = floats(state, NEW_REVERB)?;
    let width = 2.0 * width - 1.0;
    if width < 0.0 {
        near.push("its sides aren't swapped");
    }
    let (wet, dry) = (wet.max(0.0), dry.max(0.0));
    if dry > 1.0 {
        near.push("it plays quieter, by what its dry is over 0 dB");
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
    let cuts = [low_cut.map(|hertz| (3.0, hertz)), high_cut.map(|hertz| (4.0, hertz))];
    for (band, (shape, hertz)) in cuts.into_iter().flatten().enumerate() {
        for (key, value) in [
            (id::POST_ON, 1.0),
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
    let wet_db = decibels(wet) - LOUDER_DB - cut_makeup(low_cut, high_cut);
    let mix = (1.0 - dry).max(10f64.powf((wet_db - reverb::MAX_WET_GAIN_DB) / 20.0)).min(1.0);
    let level = wet_db - decibels(mix);
    values.push((id::MIX.to_owned(), mix));
    values.push((id::WET_GAIN.to_owned(), if wet <= 1e-6 { -reverb::MAX_WET_GAIN_DB } else { level }));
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
