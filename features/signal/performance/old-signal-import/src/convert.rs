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

/// The new reverb profile each old algorithm plays on, by name.
fn reverb_profile(old: f32) -> (f64, Option<&'static str>) {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let name = OLD_REVERBS.get(old.round().max(0.0) as usize).copied().unwrap_or("Hall");
    let (new, why) = match name {
        "Hall" => ("Concert Hall", None),
        "Reflections" | "FreeVerb" | "Random Space" => ("Room", Some(name)),
        other => (other, None),
    };
    (profile_index(reverb::profiles::PROFILES.iter().map(|p| p.name), new), why)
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
            for p in ["threshold", "ratio", "attack", "release", "knee", "makeup", "mix"] {
                carry(&mut out, p, p);
            }
            for p in params
                .keys()
                .filter(|p| !["threshold", "ratio", "attack", "release", "knee", "makeup", "mix"].contains(&p.as_str()))
            {
                lost(report, p, "the new compressor has no such value (old style/fold): its default kept");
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
            for p in params
                .keys()
                .filter(|p| !["style", "time", "tap_div_l", "tap_div_r", "feedback", "level", "mix"].contains(&p.as_str()))
            {
                lost(report, p, "the new delay has no such value: its default kept");
            }
            "delay"
        }
        "reverb" => {
            let (profile, approx) = reverb_profile(params.get("algorithm").copied().unwrap_or(1.0));
            out.insert("profile".into(), profile);
            if let Some(name) = approx {
                report.add(
                    place,
                    format!("reverb algorithm {name}"),
                    "no new reverb profile of that name: played as Room",
                );
            }
            if let Some(level) = params.get("level") {
                out.insert("mix".into(), wet(*level));
            }
            for p in ["decay", "size", "damping", "tone", "predelay", "modulation"] {
                carry(&mut out, p, p);
            }
            for p in params.keys().filter(|p| {
                ![
                    "algorithm",
                    "level",
                    "mix",
                    "decay",
                    "size",
                    "damping",
                    "tone",
                    "predelay",
                    "modulation",
                ]
                .contains(&p.as_str())
            }) {
                lost(report, p, "the new reverb has no such value: its default kept");
            }
            "reverb"
        }
        "eq" => {
            for band in 1..=5 {
                for (from, to) in [("freq", "freq"), ("gain", "gain"), ("q", "q"), ("on", "on")] {
                    carry(&mut out, &format!("b{band}_{from}"), &format!("{to}_{band}"));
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
                block.bypass = old.bypass;
                out.push(block);
            }
        }
    }
    if !flat.macros.is_empty() {
        let knobs: Vec<String> = flat.macros.iter().map(|m| format!("{} {:+.2}", m.id, m.value)).collect();
        report.add(
            place,
            format!("macro positions {}", knobs.join(", ")),
            "old macro offsets have no equivalent: the patch plays as its values say, the new macro bar starts at them",
        );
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
