//! Old blocks on new ones: an old chain block's kind and values as a
//! Signal block (`signal::Block`), each value in the new block's units,
//! and every value with no equivalent reported.

use std::collections::BTreeMap;

use signal::Block;

use crate::compose::{Amp, Flat, OldBlock, Pedal};
use crate::report::Report;

/// Old reverb algorithms, by index (old `plugin-processors` `reverb::ALGORITHMS`).
const OLD_REVERBS: [&str; 15] = [
    "Room",
    "Hall",
    "Plate",
    "Spring",
    "Cloud",
    "Bloom",
    "Shimmer",
    "Chorale",
    "Magneto",
    "Non-Linear",
    "Swell",
    "Reflections",
    "Velvet",
    "FreeVerb",
    "Random Space",
];

/// The new reverb profile each old algorithm and variant plays on, by
/// name: the new profiles are the same engines' variants (`reverb-dsp`'s
/// `algorithms::create(algorithm, variant)`), so the pair is exact. An
/// algorithm with one variant ignored any other (old: "out-of-range values
/// fall back to variant 0").
fn reverb_profile(old: f32, variant: f32) -> f64 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let name = OLD_REVERBS.get(old.round().max(0.0) as usize).copied().unwrap_or("Hall");
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let variant = variant.round().max(0.0) as usize;
    let variants: &[&str] = match name {
        "Hall" => &["Concert Hall", "Cathedral", "Arena"],
        "Plate" => &["Plate", "Digital Plate", "Modern Plate"],
        "Room" => &["Room", "Chamber", "Studio"],
        "Spring" => &["Spring", "Vintage Spring"],
        "Random Space" => &["Random"],
        other => &[other][..],
    };
    let new = variants.get(variant).or(variants.first()).copied().unwrap_or("Concert Hall");
    profile_index(reverb::profiles::PROFILES.iter().map(|p| p.name), new)
}

/// The reverb's wet low cut and high cut (old `low_cut`, `high_cut`: 20 Hz
/// and 20 kHz are open) as the new reverb's post-EQ cut bands, the first
/// two: `(parameter, value)`.
fn reverb_cuts(low_cut: Option<f32>, high_cut: Option<f32>) -> Vec<(String, f64)> {
    let band = |n: usize, shape: f64, hz: f32| {
        [
            (reverb::band_id(reverb::id::POST_SHAPE, n), shape),
            (reverb::band_id(reverb::id::POST_FREQ, n), f64::from(hz)),
        ]
    };
    let mut out = Vec::new();
    if let Some(hz) = low_cut.filter(|hz| *hz > 21.0) {
        out.extend(band(0, 3.0, hz));
    }
    if let Some(hz) = high_cut.filter(|hz| *hz < 19_500.0) {
        out.extend(band(1, 4.0, hz));
    }
    out
}

/// What the new reverb's post EQ multiplies its wet by for cuts at
/// `low_cut` and `high_cut` (`reverb-dsp`'s `configure_post_eq`: the
/// curve's mean over 24 points even in pitch from 20 Hz to 20 kHz, each
/// cut −12 dB an octave past its corner, at most −24, undone). Old
/// Signal's wet cuts made no such make-up, so the wet amount is divided by
/// it to keep the reverb as loud as it was.
fn post_eq_makeup(low_cut: Option<f32>, high_cut: Option<f32>) -> f64 {
    const POINTS: usize = 24;
    let low = low_cut.filter(|hz| *hz > 21.0).map(f64::from);
    let high = high_cut.filter(|hz| *hz < 19_500.0).map(f64::from);
    if low.is_none() && high.is_none() {
        return 1.0;
    }
    #[allow(clippy::cast_precision_loss)]
    let mean_db = (0..POINTS)
        .map(|k| {
            let f = 20.0 * 10f64.powf(3.0 * k as f64 / (POINTS - 1) as f64);
            let cut = |f0: f64, sign: f64| (sign * 40.0 * (f / f0.max(10.0)).max(1e-6).log10()).clamp(-24.0, 0.0);
            low.map_or(0.0, |f0| cut(f0, 1.0)) + high.map_or(0.0, |f0| cut(f0, -1.0))
        })
        .sum::<f64>()
        / POINTS as f64;
    10f64.powf(-mean_db / 20.0).clamp(0.1, 10.0)
}

/// An old delay's high cut (in its feedback loop; 8 kHz unless set, 20 kHz
/// open) as the new delay's tone: its loop's high cut is 500 Hz to 20 kHz,
/// even in pitch (`delay-engine`'s `tone_hz`).
fn delay_tone(high_cut: f32) -> f64 {
    if high_cut >= 19_999.0 {
        return 1.0;
    }
    (f64::from(high_cut.max(500.0)) / 500.0).ln() / 40f64.ln()
}

/// Old delay machines, by index (old `dsp::delay::DelayStyle`).
const OLD_DELAYS: [&str; 14] = [
    "Tape", "Clean", "Bbd", "LoFi", "Shimmer", "Reverse", "Pitch", "Rhythm", "Drum", "OilCan", "MultiTap", "Spectral", "Filter", "Reverb",
];

fn delay_profile(old: f32) -> (f64, Option<&'static str>) {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let name = OLD_DELAYS.get(old.round().max(0.0) as usize).copied().unwrap_or("Tape");
    let (new, why) = match name {
        "Clean" => ("Digital", None),
        "Bbd" => ("Bucket Brigade", None),
        "LoFi" => ("Lo-Fi", None),
        "Rhythm" => ("Rhythmic", None),
        "OilCan" => ("Oil Can", None),
        "MultiTap" => ("Multi-Tap", None),
        "Filter" => ("Filtered", None),
        "Reverb" => ("Diffuse", Some("Reverb")),
        other => (other, None),
    };
    (profile_index(delay::profiles::PROFILES.iter().map(|p| p.name), new), why)
}

fn modulation_profile(name: &str) -> f64 {
    profile_index(modulation::profiles::PROFILES.iter().map(|p| p.name), name)
}

fn profile_index<'a>(names: impl Iterator<Item = &'a str>, wanted: &str) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    names
        .enumerate()
        .find(|(_, n)| n.eq_ignore_ascii_case(wanted))
        .map_or(0.0, |(i, _)| i as f64)
}

/// An old tap division as the new delay's synced note (an index into
/// `dsp_core::time::MusicalTime::ALL`: value × 3 + straight/dotted/triplet).
/// `Ok(None)`: free time. `Err`: no equivalent.
fn note_of(old: f32) -> Result<Option<f64>, &'static str> {
    #[allow(clippy::cast_possible_truncation)]
    match old.round() as i32 {
        0 => Ok(Some(6.0)),  // quarter
        1 => Ok(Some(10.0)), // dotted eighth
        2 => Ok(Some(9.0)),  // eighth
        3 => Ok(Some(11.0)), // eighth triplet
        4 => Ok(Some(12.0)), // sixteenth
        5 => Err("golden ratio"),
        6 => Err("silver ratio"),
        8 => Ok(Some(7.0)),  // dotted quarter
        9 => Ok(Some(3.0)),  // half
        10 => Ok(Some(8.0)), // quarter triplet
        _ => Ok(None),       // free
    }
}

/// A level in dB as a wet amount, 0 to 1.
fn wet(level_db: f32) -> f64 {
    if level_db <= -60.0 {
        0.0
    } else {
        10f64.powf(f64::from(level_db) / 20.0).clamp(0.0, 1.0)
    }
}

/// An old drive position (0..1) as the capture's input trim: 0.5 is unity,
/// the ends ±12 dB (old `nam_calibrate::drive_input_db`).
#[must_use]
pub fn drive_input_db(drive: f32) -> f64 {
    -12.0 + 24.0 * f64::from(drive.clamp(0.0, 1.0))
}

/// Old compressor style `old` (Clean, FET, VCA, Optical) as the new one it
/// is nearest to: Clean, Smash (the FET's), Bus (the VCA's), Opto.
fn compressor_style(old: f64) -> f64 {
    match old.round() as i64 {
        1 => 9.0,
        2 => 5.0,
        3 => 2.0,
        _ => 0.0,
    }
}

/// The new kind for an old one, and the converted values; values an edit
/// set that have no equivalent are reported (`edited` are those).
pub fn values(
    old_kind: &str,
    params: &BTreeMap<String, f32>,
    edited: &[String],
    report: &mut Report,
    place: &str,
) -> Option<(&'static str, BTreeMap<String, f64>)> {
    let mut out = BTreeMap::new();
    let lost = |report: &mut Report, param: &str, why: &str| {
        if edited.iter().any(|e| e == param) {
            report.add(
                place,
                format!("{old_kind} {param} = {}", params.get(param).copied().unwrap_or_default()),
                why.to_owned(),
            );
        }
    };
    let carry = |out: &mut BTreeMap<String, f64>, from: &str, to: &str| {
        if let Some(v) = params.get(from) {
            out.insert(to.to_owned(), f64::from(*v));
        }
    };
    let kind = match old_kind {
        "compressor" => {
            // The old styles (Clean, FET, VCA, Optical) by the new ones'
            // numbers (`comp::CompressionStyle`), below.
            const CARRIED: [&str; 8] = ["threshold", "ratio", "attack", "release", "knee", "makeup", "mix", "style"];
            for p in CARRIED {
                carry(&mut out, p, p);
            }
            if let Some(style) = out.get_mut("style") {
                *style = compressor_style(*style);
            }
            for p in params.keys().filter(|p| !CARRIED.contains(&p.as_str())) {
                lost(
                    report,
                    p,
                    "the new compressor has no such value (old fold: its mix is the new one's fold): its default kept",
                );
            }
            "comp"
        }
        "gate" => {
            for p in ["threshold", "attack", "release"] {
                carry(&mut out, p, p);
            }
            "gate"
        }
        "pitch" => {
            carry(&mut out, "semitones", "semitones");
            carry(&mut out, "cents", "cents");
            carry(&mut out, "mix", "mix");
            for p in ["a_level", "b_semitones", "b_level", "dry"] {
                lost(
                    report,
                    p,
                    "the new pitch block is one voice: the old second voice and level split have no equivalent",
                );
            }
            "pitch"
        }
        "chorus" | "trem" | "vibrato" | "flanger" => {
            let profile = match old_kind {
                "chorus" => "CE-2",
                "trem" => "Opto",
                "vibrato" => "Vibrato",
                _ => "Flanger",
            };
            out.insert("profile".into(), modulation_profile(profile));
            for p in ["rate", "depth", "mix"] {
                carry(&mut out, p, p);
            }
            for p in params.keys().filter(|p| !["rate", "depth", "mix"].contains(&p.as_str())) {
                lost(
                    report,
                    p,
                    "the new modulation block has no such value (old engine choice): its profile is the nearest family's",
                );
            }
            "modulation"
        }
        "delay" => {
            let (profile, approx) = delay_profile(params.get("style").copied().unwrap_or(0.0));
            out.insert("profile".into(), profile);
            if let Some(name) = approx {
                lost(
                    report,
                    "style",
                    &format!("the old {name} delay machine has no new profile: played as Diffuse"),
                );
            }
            if let Some(time) = params.get("time") {
                out.insert("time_l".into(), f64::from(*time));
                out.insert("time_r".into(), f64::from(*time));
            }
            let l = params.get("tap_div_l").copied().unwrap_or(7.0);
            let r = params.get("tap_div_r").copied().unwrap_or(l);
            match (note_of(l), note_of(r)) {
                (Ok(Some(nl)), Ok(Some(nr))) => {
                    out.insert("time_sync".into(), 1.0);
                    out.insert("div_l".into(), nl);
                    out.insert("div_r".into(), nr);
                }
                (Ok(None), Ok(None)) => {
                    out.insert("time_sync".into(), 0.0);
                }
                (a, b) => {
                    out.insert("time_sync".into(), 0.0);
                    let why = a.err().or(b.err()).unwrap_or("left and right synced differently");
                    report.add(
                        place,
                        format!("delay tap division {l}/{r}"),
                        format!(
                            "no equivalent ({why}): free time ({} ms) kept",
                            params.get("time").copied().unwrap_or_default()
                        ),
                    );
                }
            }
            out.insert("link".into(), if (l - r).abs() < 0.5 { 1.0 } else { 0.0 });
            carry(&mut out, "feedback", "feedback");
            if let Some(level) = params.get("level") {
                out.insert("mix".into(), wet(*level));
            }
            // The high cut in the loop: old's 8 kHz unless set.
            out.insert("tone".into(), delay_tone(params.get("high_cut").copied().unwrap_or(8_000.0)));
            // Duck Sens 0 to 18, its amount sens / 18 (old `fx-blocks`).
            if let Some(sens) = params.get("duck_sens") {
                out.insert(
                    "duck".into(),
                    if *sens > 0.05 {
                        (f64::from(*sens) / 18.0).clamp(0.0, 1.0)
                    } else {
                        0.0
                    },
                );
            }
            const MAPPED: [&str; 9] = [
                "style",
                "time",
                "tap_div_l",
                "tap_div_r",
                "feedback",
                "level",
                "mix",
                "high_cut",
                "duck_sens",
            ];
            for p in params.keys().filter(|p| !MAPPED.contains(&p.as_str())) {
                lost(report, p, "the new delay has no such value: its default kept");
            }
            "delay"
        }
        "reverb" => {
            let profile = reverb_profile(
                params.get("algorithm").copied().unwrap_or(1.0),
                params.get("variant").copied().unwrap_or(0.0),
            );
            out.insert("profile".into(), profile);
            let (low_cut, high_cut) = (params.get("low_cut").copied(), params.get("high_cut").copied());
            out.extend(reverb_cuts(low_cut, high_cut));
            if let Some(level) = params.get("level") {
                out.insert("mix".into(), wet(*level) / post_eq_makeup(low_cut, high_cut));
            }
            for p in ["decay", "size", "damping", "tone", "predelay", "modulation"] {
                carry(&mut out, p, p);
            }
            const MAPPED: [&str; 12] = [
                "algorithm",
                "variant",
                "level",
                "mix",
                "decay",
                "size",
                "damping",
                "tone",
                "predelay",
                "modulation",
                "low_cut",
                "high_cut",
            ];
            for p in params.keys().filter(|p| !MAPPED.contains(&p.as_str())) {
                lost(report, p, "the new reverb has no such value: its default kept");
            }
            "reverb"
        }
        "eq" => {
            for band in 1..=5 {
                for (from, to) in [("freq", "freq"), ("gain", "gain"), ("q", "q"), ("on", "on")] {
                    carry(&mut out, &format!("b{band}_{from}"), &format!("{to}_{band}"));
                }
                // Said, or the first two are the shelves a new one's are.
                if ["freq", "gain", "q", "on"]
                    .iter()
                    .any(|p| params.contains_key(&format!("b{band}_{p}")))
                {
                    out.insert(format!("type_{band}"), 0.0);
                }
                for p in ["shape", "slope", "used"] {
                    lost(
                        report,
                        &format!("b{band}_{p}"),
                        "old EQ band shapes and slopes have no sure equivalent: the band is a bell",
                    );
                }
            }
            "eq"
        }
        _ => return None,
    };
    Some((kind, out))
}

/// The new id of an old chain block, when it has one.
fn new_id(old: &str) -> Option<&'static str> {
    Some(match old {
        "Transpose" => "transpose",
        "Pitch" => "pitch",
        "Harmonizer" => "harmonizer",
        "Pre Comp" => "precomp",
        "Pre Mod" => "premod",
        "Pre Delay" => "predelay",
        "Pre Motion" => "premotion",
        "Pre Verb" => "spring",
        "Gate" => "gate",
        "Post Comp" => "comp",
        "Amp EQ" => "ampeq",
        "Tremolo" => "trem",
        "Vibrato" => "vibrato",
        "Chorus" => "chorus",
        "Flanger" => "flanger",
        "DLY 1" => "delay",
        "DLY 2" => "delay2",
        "VERB 1" => "verb",
        "VERB 2" => "verb2",
        _ => return None,
    })
}

/// Blocks a hold-row switch toggles: always in the chain, so the switch
/// has something to press.
const ALWAYS: [&str; 2] = ["Pitch", "DLY 1"];

/// Where a capture lands: `<captures>/<folder>/<file>`, its folder the amp
/// or pedal it is a capture of.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Capture {
    /// As the old file says it (`models/X.nam`, an absolute path).
    pub old: String,
    pub folder: String,
    pub file: String,
}

impl Capture {
    #[must_use]
    pub fn of(old: &str, folder: &str) -> Capture {
        let file = old.rsplit(['/', '\\']).next().unwrap_or(old).to_owned();
        Capture {
            old: old.to_owned(),
            folder: folder_name(folder),
            file,
        }
    }

    /// Its new path under `captures`.
    #[must_use]
    pub fn path(&self, captures: &str) -> String {
        format!("{captures}/{}/{}", self.folder, self.file)
    }
}

/// `name` as one folder's name: no slashes, never empty or hidden.
#[must_use]
pub fn folder_name(name: &str) -> String {
    let clean: String = name
        .trim()
        .chars()
        .map(|c| if matches!(c, '/' | '\\' | ':') { '-' } else { c })
        .collect();
    let clean = clean.trim_start_matches('.').trim().to_owned();
    if clean.is_empty() { "Imported".to_owned() } else { clean }
}

fn nam(id: &str, name: &str, path: String, input_db: f64, output_db: f64, bypass: bool) -> Block {
    let mut block = Block::signal(id, "nam");
    block.name = name.to_owned();
    block.state = Some(path);
    block.params.insert("input_db".into(), input_db);
    block.params.insert("output_db".into(), output_db);
    block.bypass = bypass;
    block
}

/// The lanes of a chain with two amps in parallel: what comes before the
/// amps, each amp, and what comes after.
const MAIN: &str = "Main";
const AMP_L: &str = "Amp L";
const AMP_R: &str = "Amp R";
const POST: &str = "Post";

/// Each amp's level in the blend: old Signal summed the two at half
/// (`amp_blend`), so two amps as loud as one play as loud as one.
const BLEND_DB: f32 = -6.020_6;

/// Whether the patch plays its second amp: one is loaded and no edit
/// switched it off (old Studio's `settle_amp_stage`).
fn second_amp_on(flat: &Flat) -> bool {
    flat.amp2.is_some()
        && !flat
            .overrides
            .iter()
            .rev()
            .find(|o| o.op.eq_ignore_ascii_case("bypass") && o.block.eq_ignore_ascii_case("Amp R"))
            .is_some_and(|o| o.value >= 0.5)
}

/// A patch's new chain as lanes, from its old chain's state; the captures
/// it plays are added to `captures`. One lane, `Main`, front to back; or,
/// with the second amp on, four: `Main` (up to the amps) into `Amp L`
/// and, by a send, `Amp R`, each at half, both into `Post` (the rest),
/// which goes to the outputs.
pub fn lanes(
    flat: &Flat,
    chain: &[OldBlock],
    captures_root: &str,
    captures: &mut Vec<Capture>,
    report: &mut Report,
    place: &str,
) -> Vec<signal::Layer> {
    let blocks = blocks(flat, chain, captures_root, captures, report, place);
    let lane = |name: &str, input: Vec<u16>, blocks: Vec<Block>| signal::Layer {
        name: name.into(),
        input,
        output: 0,
        blocks,
        ..signal::Layer::default()
    };
    let is = |b: &Block, ids: &[&str]| ids.contains(&b.id.as_str());
    let amp_r_at = blocks.iter().position(|b| b.id == "amp-r");
    let amp_l_at = blocks.iter().position(|b| b.id == "amp");
    let (Some(r), Some(l)) = (amp_r_at, amp_l_at) else {
        return vec![lane(MAIN, vec![0, 1], blocks)];
    };
    let mut pre = blocks;
    let mut post = pre.split_off(l);
    let rest = post.split_off(r - l);
    let amp_l: Vec<Block> = post.into_iter().filter(|b| is(b, &["amp", "cab"])).collect();
    let (amp_r, post): (Vec<Block>, Vec<Block>) = rest.into_iter().partition(|b| is(b, &["amp-r", "cab-r"]));
    let mut main = lane(MAIN, vec![0, 1], pre);
    main.to = Some(AMP_L.into());
    main.sends = vec![signal::LayerSend::to(AMP_R, 0.0)];
    let mut left = lane(AMP_L, Vec::new(), amp_l);
    left.to = Some(POST.into());
    left.gain_db = BLEND_DB;
    let mut right = lane(AMP_R, Vec::new(), amp_r);
    right.to = Some(POST.into());
    right.gain_db = BLEND_DB;
    vec![main, left, right, lane(POST, Vec::new(), post)]
}

/// A patch's new chain, front to back, from its old chain's state; the
/// captures it plays are added to `captures`.
fn blocks(
    flat: &Flat,
    chain: &[OldBlock],
    captures_root: &str,
    captures: &mut Vec<Capture>,
    report: &mut Report,
    place: &str,
) -> Vec<Block> {
    let mut out = Vec::new();
    let mut take = |c: Capture| -> String {
        let path = c.path(captures_root);
        if !captures.contains(&c) {
            captures.push(c);
        }
        path
    };
    for old in chain {
        match old.name {
            "Boost" | "Drive 1" | "Drive 2" | "Drive 3" => {
                let Some(pedal) = flat.pedals.iter().find(|p| p.slot.eq_ignore_ascii_case(old.name)) else {
                    if !old.bypass {
                        report.add(
                            place,
                            format!("{} on, no pedal in it", old.name),
                            "an empty drive slot passes the guitar through: left out",
                        );
                    }
                    continue;
                };
                out.push(pedal_block(pedal, old, &mut take));
            }
            "Amp L" => match &flat.amp {
                Some(amp) => {
                    out.extend(amp_blocks(amp, old, "amp", "cab", &mut take));
                }
                None => report.add(place, "Amp L with no capture", "the patch names no amp: it has none"),
            },
            "Cab L" | "Cab R" => {}
            "Amp R" => match &flat.amp2 {
                Some(amp) if second_amp_on(flat) && flat.amp.is_some() => {
                    let mut on = old.clone();
                    on.bypass = false;
                    out.extend(amp_blocks(amp, &on, "amp-r", "cab-r", &mut take));
                }
                Some(amp) => {
                    let _ = take(Capture::of(&amp.nam, &amp.family));
                    if !amp.cab.is_empty() {
                        let _ = take(Capture::of(&amp.cab, &amp.family));
                    }
                    let why = if flat.amp.is_none() {
                        "a second amp with no first: left out (its capture is copied, in the Browser)"
                    } else {
                        "switched off in the patch: left out, the first amp plays alone (its capture is copied, in the Browser)"
                    };
                    report.add(place, format!("Amp R (second amp, off) {:?}", amp.nam), why);
                }
                None => {}
            },
            "Patch Trim" => {
                if let Some(pan) = old.params.get("pan").filter(|p| p.abs() > 1e-3) {
                    report.add(place, format!("Patch Trim pan = {pan}"), "a patch's pan has no equivalent: centred");
                }
            }
            "Limiter" => {
                let mut block = Block::signal("limit", "limiter");
                block.name = "Limit".into();
                block.params.insert("in_gain".into(), f64::from(flat.level_db + flat.trim_db));
                if let Some(t) = old.params.get("threshold") {
                    block.params.insert("ceiling".into(), f64::from(*t));
                }
                block.bypass = old.bypass;
                out.push(block);
                // The footswitch boost: a clean +4 dB, held on switch 1.
                let mut boost = Block::signal("boost", "eq");
                boost.name = "Boost".into();
                let db = if flat.boost_db > 0.0 { f64::from(flat.boost_db) } else { 4.0 };
                boost.params.insert("output_gain".into(), db);
                boost.bypass = true;
                let at = out.len() - 1;
                out.insert(at, boost);
            }
            "Volume Pedal" => {
                if old.params.get("gain_db").is_some_and(|g| g.abs() > 1e-3) {
                    report.add(
                        place,
                        format!("Volume Pedal gain = {} dB", old.params["gain_db"]),
                        "the volume pedal has no equivalent: left out",
                    );
                }
            }
            "Dive Bomb" | "Filter" | "Rotary" | "Phaser" | "Master EQ" => {
                if !old.bypass {
                    report.add(place, format!("{} (on)", old.name), "no equivalent block: left out");
                } else if !old.edited.is_empty() {
                    report.add(
                        place,
                        format!("{} (off) values {:?}", old.name, old.edited),
                        "no equivalent block: left out",
                    );
                }
            }
            name => {
                let Some(id) = new_id(name) else { continue };
                if old.bypass && !old.touched && !ALWAYS.contains(&name) {
                    continue;
                }
                let Some((kind, params)) = values(old.kind, &old.params, &old.edited, report, &format!("{place} · {name}")) else {
                    continue;
                };
                let mut block = Block::signal(id, kind);
                block.name = name.to_owned();
                block.params = params;
                // Free: its notes are the ones it had before a delay opened
                // synced.
                block.state_delay_times(signal::Since::Before);
                block.bypass = old.bypass;
                out.push(block);
            }
        }
    }
    out
}

fn pedal_block(pedal: &Pedal, old: &OldBlock, take: &mut impl FnMut(Capture) -> String) -> Block {
    let path = take(Capture::of(&pedal.nam, &pedal.pedal));
    let drive = old.params.get("drive").copied().unwrap_or(0.5);
    let id = match old.name {
        "Boost" => "boost-pedal".to_owned(),
        other => other.to_lowercase().replace(' ', "-"),
    };
    nam(
        &id,
        &format!("{} ({})", pedal.pedal, pedal.option),
        path,
        drive_input_db(drive),
        f64::from(pedal.level_db),
        old.bypass,
    )
}

fn amp_blocks(amp: &Amp, old: &OldBlock, amp_id: &str, cab_id: &str, take: &mut impl FnMut(Capture) -> String) -> Vec<Block> {
    let path = take(Capture::of(&amp.nam, &amp.family));
    let input = old.params.get("drive").map_or(0.0, |d| drive_input_db(*d));
    let name = Capture::of(&amp.nam, &amp.family).file.trim_end_matches(".nam").to_owned();
    let mut blocks = vec![nam(
        amp_id,
        &format!("{} · {name}", amp.family),
        path,
        input,
        f64::from(amp.level_db),
        old.bypass,
    )];
    if !amp.cab.is_empty() {
        let ir = take(Capture::of(&amp.cab, &amp.family));
        let mut cab = Block::signal(cab_id, "cab");
        cab.name = "Cab".into();
        cab.asset = Some(signal::AssetRef { path: ir, blake3: None });
        blocks.push(cab);
    }
    blocks
}

/// The blocks a module preset (or a Core, a tone) sets, from its old
/// chain's state: only those it touched, its amp and cab, its pedals.
pub fn module_blocks(
    flat: &Flat,
    chain: &[OldBlock],
    captures_root: &str,
    captures: &mut Vec<Capture>,
    report: &mut Report,
    place: &str,
) -> Vec<Block> {
    let mut kept: Vec<String> = chain
        .iter()
        .filter(|old| old.touched)
        .filter_map(|old| match old.name {
            "Boost" => Some("boost-pedal".to_owned()),
            "Drive 1" | "Drive 2" | "Drive 3" => Some(old.name.to_lowercase().replace(' ', "-")),
            name => new_id(name).map(str::to_owned),
        })
        .collect();
    for p in &flat.pedals {
        kept.push(if p.slot.eq_ignore_ascii_case("Boost") {
            "boost-pedal".to_owned()
        } else {
            p.slot.to_lowercase().replace(' ', "-")
        });
    }
    if flat.amp.is_some() {
        kept.extend(["amp".to_owned(), "cab".to_owned()]);
    }
    // What a whole patch's chain would say that a module's doesn't: no amp,
    // the patch's own level and macros.
    let mut scratch = Report::default();
    let blocks = blocks(flat, chain, captures_root, captures, &mut scratch, place);
    for u in scratch
        .unmapped
        .into_iter()
        .filter(|u| !u.what.starts_with("Amp L with no capture"))
    {
        report.add(u.place, u.what, u.why);
    }
    blocks.into_iter().filter(|b| kept.contains(&b.id)).collect()
}
