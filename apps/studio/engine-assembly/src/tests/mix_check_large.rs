//! The mix check on a large made-up mix: faults put in on purpose, each of
//! which has to be found, among what looks like them and is meant, none of
//! which may be listed. Noise made here, nothing else.
//!
//! The ignored test is the same at 250 tracks with three items stacked on
//! each, timed: `cargo test -p studio-engine --lib -- --ignored --nocapture
//! mix_check_large`.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::Instant,
};

use automation::{AutomationAction, Envelope, EnvelopeId, Target};
use curve::Point as At;
use effect_chains::{EffectsAction, Owner};
use mixer::{MixerAction, StripId};
use project::{Project as _, ProjectAction};
use routing::{Channels, RoutingAction, Send, SendId};
use serde_json::{Value, json};
use signal::{Block, ChainAction};
use time::SampleRate;
use track::TrackId;

use super::{effect_settings::run, studio_parts};
use crate::{Config, Engine, Output};

/// A mix as it's put together: by name, as a person knows it.
struct Mix {
    folder: std::path::PathBuf,
    seconds: u32,
    stacked: u64,
    tracks: Vec<Value>,
    items: Vec<Value>,
    ids: BTreeMap<String, u64>,
    edits: Vec<ProjectAction>,
    next: u64,
}

const RATE: u32 = 48_000;

fn write(path: &Path, seconds: u32, sample: impl Fn(u32) -> f64) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for at in 0..seconds * RATE {
        writer.write_sample((sample(at) * 32_767.0) as i16).unwrap();
    }
    writer.finalize().unwrap();
}

/// Noise of its own for every `seed`.
fn noise(seed: u32, at: u32) -> f64 {
    let mut x = (at ^ seed.wrapping_mul(0x9E37_79B9)).wrapping_mul(0x85EB_CA6B);
    x ^= x >> 13;
    x = x.wrapping_mul(0xC2B2_AE35);
    x ^= x >> 16;
    (f64::from(x) / f64::from(u32::MAX) - 0.5) * 0.1
}

impl Mix {
    fn new(folder: &Path, seconds: u32, stacked: u64) -> Mix {
        std::fs::create_dir_all(folder.join("Media")).unwrap();
        Mix {
            folder: folder.to_owned(),
            seconds,
            stacked,
            tracks: Vec::new(),
            items: Vec::new(),
            ids: BTreeMap::new(),
            edits: Vec::new(),
            next: 10_000,
        }
    }

    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn at(&self, name: &str) -> TrackId {
        TrackId(*self.ids.get(name).unwrap_or_else(|| panic!("no track {name}")))
    }

    fn bus(&mut self, name: &str, parent: Option<&str>) {
        let id = self.tracks.len() as u64 + 1;
        assert!(self.ids.insert(name.to_owned(), id).is_none(), "{name} twice");
        let mut track = json!({ "id": id, "name": name });
        if let Some(parent) = parent {
            track["parent"] = json!(self.at(parent));
        }
        self.tracks.push(track);
    }

    /// A track playing noise of its own, or the recording of another.
    fn plays(&mut self, name: &str, parent: Option<&str>, file: Option<&str>) {
        self.bus(name, parent);
        let track = self.ids[name];
        let file = file.map_or_else(|| format!("Media/{track}.wav"), ToOwned::to_owned);
        let path = self.folder.join(&file);
        if !path.exists() {
            write(&path, self.seconds, |at| noise(track as u32, at));
        }
        let length = f64::from(self.seconds) / self.stacked as f64;
        for n in 0..self.stacked {
            let id = self.id();
            let position = length * n as f64;
            self.items.push(json!({
                "id": id, "track": track, "kind": "audio", "position": position, "length": length,
                "offset": position, "data": { "source": file },
            }));
        }
    }

    fn effect(&mut self, owner: Owner, kind: &str, settings: &[(&str, f64)], bypass: bool) -> u64 {
        let id = self.id();
        let block = Block {
            bypass,
            params: settings.iter().map(|(name, value)| ((*name).to_owned(), *value)).collect(),
            ..Block::signal(id.to_string(), kind)
        };
        self.add(owner, block);
        id
    }

    fn add(&mut self, owner: Owner, block: Block) {
        let action = ChainAction::AddBlock {
            layer: signal::MAIN.into(),
            block,
            at: None,
        };
        self.edits.push(EffectsAction { owner, action }.into());
    }

    fn on(&mut self, name: &str, kind: &str, settings: &[(&str, f64)]) -> u64 {
        self.effect(Owner::Track(self.at(name)), kind, settings, false)
    }

    fn mute(&mut self, name: &str) {
        let id = StripId::Track(self.at(name));
        self.edits.push(MixerAction::SetMute { id, muted: true }.into());
    }

    fn cut(&mut self, name: &str) {
        let track = self.at(name);
        self.edits.push(RoutingAction::SetParentSend { track, on: false }.into());
    }

    fn send(&mut self, from: &str, to: &str, gain: f64, output: u32) {
        let id = SendId(self.id());
        let mut send = Send::to_track(id, self.at(from), self.at(to));
        send.gain = gain;
        send.audio = Some(Channels {
            start: 2 * (output - 1),
            count: 2,
        });
        self.edits.push(RoutingAction::AddSend { send }.into());
    }

    fn rides(&mut self, target: Target, values: &[f64]) {
        let mut envelope = Envelope::new(EnvelopeId(self.id()), target);
        envelope.points = values.iter().enumerate().map(|(n, value)| At::new(n as f64, *value)).collect();
        self.edits.push(AutomationAction::AddEnvelope { envelope }.into());
    }

    fn open(self) -> (Engine, BTreeMap<String, u64>) {
        let song = self.folder.join("song.json");
        std::fs::write(&song, json!({ "tracks": self.tracks, "items": self.items }).to_string()).unwrap();
        let engine = studio_parts::start(Config {
            output: Output::Offline,
            block_frames: 512,
            rate: SampleRate::constant(RATE),
            ..Config::default()
        })
        .unwrap();
        engine.open(&song).unwrap();
        engine.project.execute_all(self.edits).unwrap();
        (engine, self.ids)
    }
}

/// A made-up library: one kit whose room is 14 dB under the close mic.
fn library(folder: &Path) {
    for name in ["Presets", "Engines"] {
        std::fs::create_dir_all(folder.join(name)).unwrap();
    }
    for name in ["tom", "lost"] {
        let text = format!("name {name}\nblock {{ pack {name}.signalpack }}\n");
        std::fs::write(folder.join(format!("Engines/{name}.signalengine")), text).unwrap();
    }
    kit(&folder.join("Presets/Made Up.signalpreset"), "../Engines/tom.signalengine", -14.0);
}

fn kit(file: &Path, engine: &str, room_db: f64) {
    let text = format!(
        "name \"Made Up\"\nengines ( {{ id tom, engine \"{engine}\" }} )\nnote_routing ( {{ note 45, targets (tom) }} )\nrouting ( {{ from tom.close, to master }} {{ from tom.room, to main2, gain_db {room_db} }} )\n"
    );
    std::fs::write(file, text).unwrap();
}

/// What's planted: the kind it has to be found as, and a track it names.
type Planted = Vec<(&'static str, &'static str)>;

/// The mix, its faults (found in the song alone; found by listening) and
/// what is meant though it looks like one.
fn mix(mix: &mut Mix, filler: u32) -> (Planted, Planted, Vec<&'static str>) {
    mix.bus("Mix Bus", None);
    for folder in ["Drums", "Bass", "Guitars", "Keys", "Vocals", "Effects", "Strings", "Backings"] {
        mix.bus(folder, Some("Mix Bus"));
    }
    // What a mix is mostly: audio with an EQ and a compressor that do something.
    let folders = ["Guitars", "Keys", "Vocals", "Strings", "Backings"];
    for n in 0..filler {
        let name = format!("Part {n}");
        mix.plays(&name, Some(folders[n as usize % folders.len()]), None);
        mix.on(&name, "eq", &[("on_1", 1.0), ("gain_1", -3.0)]);
        mix.on(&name, "comp", &[]);
    }

    // Faults.
    for name in ["Kick In", "Snare Bottom", "Ride"] {
        mix.plays(name, Some("Drums"), None);
    }
    mix.mute("Kick In");
    let down = StripId::Track(mix.at("Snare Bottom"));
    mix.edits.push(MixerAction::SetVolume { id: down, gain: 0.0 }.into());
    mix.bus("Percussion", Some("Drums"));
    mix.plays("Congas", Some("Percussion"), None);
    mix.plays("Bongos", Some("Percussion"), None);
    mix.mute("Percussion");
    mix.plays("Tambourine", Some("Drums"), None);
    mix.cut("Tambourine");
    mix.plays("Kick Trigger", Some("Drums"), None);
    mix.plays("Click", None, None);
    // An instrument's far room on two tracks.
    mix.plays("Room A", Some("Drums"), None);
    mix.plays("Room B", Some("Drums"), None);
    mix.bus("Old Sampler", None);
    mix.cut("Old Sampler");
    mix.send("Old Sampler", "Room A", 1.0, 3);
    mix.send("Old Sampler", "Room B", 2.0, 3);
    // Sent into the folder it's already in.
    mix.plays("Organ", Some("Keys"), None);
    mix.send("Organ", "Keys", 1.0, 1);
    mix.plays("Choir", Some("Backings"), None);
    mix.plays("Choir again", Some("Backings"), Some(&format!("Media/{}.wav", mix.ids["Choir"])));
    mix.plays("Lead Guitar", Some("Guitars"), None);
    let lead = Owner::Track(mix.at("Lead Guitar"));
    mix.effect(lead, "reverb", &[], true);
    mix.effect(lead, "comp", &[], true);
    mix.on("Ride", "eq", &[]);
    mix.plays("Piano", Some("Keys"), None);
    mix.on("Piano", "gain", &[]);
    mix.plays("Sub", Some("Bass"), None);
    mix.on("Sub", "comp", &[("scsrc", 1.0)]);
    mix.plays("Pad", Some("Keys"), None);
    mix.rides(Target::Volume(mix.at("Pad")), &[0.5, 0.5]);
    mix.plays("Shaker", Some("Drums"), None);
    mix.rides(Target::Pan(mix.at("Shaker")), &[-0.4, -0.4]);

    // By listening.
    mix.plays("Tom Mic", Some("Drums"), None);
    mix.on("Tom Mic", "gate", &[("threshold", 0.0)]);
    mix.bus("Snare", Some("Drums"));
    mix.plays("Top", Some("Snare"), None);
    let top = mix.ids["Top"] as u32;
    let under = "Media/under.wav";
    write(&mix.folder.join(under), mix.seconds, |at| -0.8 * noise(top, at));
    mix.plays("Under", Some("Snare"), Some(under));

    // Meant, each beside what it looks like.
    mix.plays("Lead Vocal", Some("Vocals"), None);
    for name in ["Lead Vocal alt", "Guitar old take", "Vocal print"] {
        mix.plays(name, Some("Vocals"), None);
        mix.mute(name);
    }
    mix.bus("Unused", Some("Vocals"));
    mix.plays("Ad lib", Some("Unused"), None);
    mix.mute("Unused");
    // A parallel chain far down, and a reverb everything is sent to.
    mix.bus("Crush", Some("Drums"));
    mix.on("Crush", "comp", &[]);
    let crush = StripId::Track(mix.at("Crush"));
    mix.edits.push(MixerAction::SetVolume { id: crush, gain: 0.05 }.into());
    mix.bus("Hall", Some("Effects"));
    mix.on("Hall", "reverb", &[]);
    for name in ["Ride", "Shaker", "Lead Vocal"] {
        mix.send(name, "Crush", 1.0, 1);
        mix.send(name, "Hall", 0.3, 1);
    }
    // A trigger that only opens a gate, and a gate that opens.
    mix.plays("Snare Trig", Some("Drums"), None);
    mix.cut("Snare Trig");
    mix.plays("Snare Mic", Some("Drums"), None);
    mix.on("Snare Mic", "gate", &[("threshold", -60.0)]);
    // A reference beside the mix bus: one muted, one only to the headphones.
    mix.plays("Reference", None, None);
    mix.mute("Reference");
    for name in ["Reference B", "Guide Vocal"] {
        mix.plays(name, None, None);
        mix.cut(name);
        let id = SendId(mix.id());
        let mut send = Send::to_hardware(id, mix.at(name));
        send.gain = 0.5;
        mix.edits.push(RoutingAction::AddSend { send }.into());
    }
    // The mastering chain put by.
    for kind in ["eq", "comp", "limiter"] {
        mix.effect(Owner::Master, kind, &[], true);
    }
    // Automation that moves, and a mute that opens.
    mix.plays("Strings Swell", Some("Strings"), None);
    mix.rides(Target::Volume(mix.at("Strings Swell")), &[0.0, 1.0]);
    mix.plays("Drop", Some("Effects"), None);
    mix.rides(Target::Mute(mix.at("Drop")), &[1.0, 0.0]);
    // One recording through two sounds: clean, and an amp.
    mix.plays("Bass Clean", Some("Bass"), None);
    mix.plays("Bass Amp", Some("Bass"), Some(&format!("Media/{}.wav", mix.ids["Bass Clean"])));
    mix.on("Bass Amp", "amp-sim", &[]);
    // Played twice, one to each side.
    for (name, pan) in [("Rhythm L", -1.0), ("Rhythm R", 1.0)] {
        mix.plays(name, Some("Guitars"), None);
        let id = StripId::Track(mix.at(name));
        mix.edits.push(MixerAction::SetPan { id, pan }.into());
    }
    (
        vec![
            ("not_heard", "Kick In"),
            ("not_heard", "Snare Bottom"),
            ("not_heard", "Percussion"),
            ("not_heard", "Tambourine"),
            ("not_for_the_mix", "Kick Trigger"),
            ("not_for_the_mix", "Click"),
            ("doubled", "Old Sampler"),
            ("doubled", "Organ"),
            ("doubled", "Choir"),
            ("bypassed_effects", "Lead Guitar"),
            ("idle_effect", "Ride"),
            ("idle_effect", "Piano"),
            ("key", "Sub"),
            ("held_by_automation", "Pad"),
            ("held_by_automation", "Shaker"),
        ],
        vec![("silenced_by_effects", "Tom Mic"), ("cancelling", "Snare")],
        vec![
            "Lead Vocal alt",
            "Guitar old take",
            "Vocal print",
            "Unused",
            "Crush",
            "Hall",
            "Snare Trig",
            "Snare Mic",
            "Reference",
            "Reference B",
            "Guide Vocal",
            "the master's chain",
            "Strings Swell",
            "Drop",
            "Bass Clean",
            "Bass Amp",
            "Rhythm L",
            "Rhythm R",
        ],
    )
}

/// Three samplers: a tom at full level, one as its kit has it, and one
/// nobody can tell the kit of.
fn samplers(mix: &mut Mix, library: &Path) {
    let sound = |name: &str| library.join(format!("Engines/{name}.signalengine")).display().to_string();
    let files = [("Toms Loud", "tom", 0.0), ("Toms", "tom", -14.0), ("Toms Lost", "lost", 0.0)];
    for (name, engine, room) in files {
        let preset = mix.folder.join(format!("{name}.signalpreset"));
        kit(&preset, &sound(engine), room);
        mix.bus(name, None);
        mix.cut(name);
        let id = mix.id();
        let block = Block {
            state: Some(preset.display().to_string()),
            ..Block::signal(id.to_string(), "sampler")
        };
        let owner = Owner::Track(mix.at(name));
        mix.add(owner, block);
        for (output, mic) in [(1, "Close"), (2, "Far")] {
            let to = format!("{name} {mic}");
            mix.bus(&to, Some("Drums"));
            mix.send(name, &to, 1.0, output);
        }
    }
}

/// What's listed, as `(kind, its tracks' names)`.
fn listed(report: &Value, ids: &BTreeMap<String, u64>) -> Vec<(String, BTreeSet<String>)> {
    let named = |id: &Value| {
        let of = ids.iter().find(|(_, each)| Some(**each) == id.as_u64());
        of.expect("a track").0.clone()
    };
    let one = |finding: &Value| {
        let tracks = finding["tracks"].as_array().unwrap().iter().map(named).collect();
        (finding["kind"].as_str().unwrap().to_owned(), tracks)
    };
    report["findings"].as_array().unwrap().iter().map(one).collect()
}

/// Each of `planted` is in `report`, and nothing else is. What's wrong
/// otherwise, in words.
fn compared(report: &Value, ids: &BTreeMap<String, u64>, planted: &Planted) -> (usize, Vec<String>, Vec<String>) {
    let mut rest = listed(report, ids);
    let mut missed = Vec::new();
    for (kind, track) in planted {
        match rest.iter().position(|(each, tracks)| each == kind && tracks.contains(*track)) {
            Some(at) => drop(rest.remove(at)),
            None => missed.push(format!("{kind}: {track}")),
        }
    }
    let extra = rest.into_iter().map(|(kind, tracks)| format!("{kind}: {tracks:?}")).collect();
    (planted.len() - missed.len(), missed, extra)
}

/// A point heard in one pass with the others is as loud as rendered alone.
fn one_pass_is_each_alone(engine: &Engine, ids: &BTreeMap<String, u64>) {
    use render::{Point, Span, Tap};
    let at = |name: &str, at: Tap| Point {
        track: TrackId(ids[name]),
        at,
    };
    let points = vec![
        at("Tom Mic", Tap::PreFx),
        at("Tom Mic", Tap::PostFx),
        at("Snare", Tap::PreFx),
        at("Top", Tap::PostFader),
    ];
    let span = Span::new(0.5, 1.5);
    let together = mix_checking::levels(&*engine.mixdown, points.clone(), span).unwrap();
    let alone = engine.each_level(points, span).unwrap();
    for (point, level) in &alone {
        assert!(
            (level - together[point]).abs() < 0.1,
            "{point:?}: {level} alone, {} together",
            together[point]
        );
    }
}

fn trial(filler: u32, seconds: u32, stacked: u64, listen: Value, timed: bool) {
    let folder = tempfile::tempdir().unwrap();
    let shelf = tempfile::tempdir().unwrap();
    library(shelf.path());

    // The samplers in a song of their own: their sounds aren't there to play,
    // only the files that say how loud.
    let mut small = Mix::new(&folder.path().join("Samplers"), 1, 1);
    small.bus("Drums", None);
    samplers(&mut small, shelf.path());
    let (engine, ids) = small.open();
    let report = run(&engine, "mix_check.check_mix", json!({})).unwrap().unwrap();
    let (found, missed, extra) = compared(&report, &ids, &vec![("sample_level", "Toms Loud")]);
    assert_eq!((found, missed, extra), (1, vec![], vec![]), "{report}");
    assert!(
        report["notes"][0]
            .as_str()
            .unwrap()
            .contains("Can't tell which kit these on Toms Lost"),
        "{report}"
    );

    let mut large = Mix::new(&folder.path().join("Mix"), seconds, stacked);
    let (planted, by_ear, meant) = mix(&mut large, filler);
    let (tracks, items) = (large.tracks.len(), large.items.len());
    let (engine, ids) = large.open();
    for (slot, from) in [("Snare Mic", "Snare Trig")] {
        let state = engine.project.state();
        let chain = state.effects.chain(Owner::Track(TrackId(ids[slot]))).unwrap();
        let slot: u64 = chain.lanes[0].blocks[0].id.parse().unwrap();
        run(&engine, "effect_settings.key_from", json!({ "slot": slot, "from": ids[from] })).unwrap();
    }
    let before = engine.project.state();
    let asked = |what: Value| {
        let begun = Instant::now();
        let report = run(&engine, "mix_check.check_mix", what).unwrap().unwrap();
        (report, begun.elapsed())
    };
    let (report, read) = asked(json!({}));
    let (found, missed, extra) = compared(&report, &ids, &planted);
    println!("{tracks} tracks, {items} items, {} meant on purpose", meant.len());
    println!(
        "  from the song: {found} of {} found, missed {missed:?}, wrongly listed {extra:?}, {read:.2?}",
        planted.len()
    );
    println!("  notes: {}", report["notes"]);
    let all: Planted = planted.iter().chain(&by_ear).copied().collect();
    let (report, heard) = asked(json!({ "listen": listen }));
    let (found_heard, missed_heard, extra_heard) = compared(&report, &ids, &all);
    println!(
        "  listening to {listen}: {found_heard} of {} found, missed {missed_heard:?}, wrongly listed {extra_heard:?}, {heard:.2?}",
        all.len()
    );
    assert!(missed.is_empty() && extra.is_empty(), "missed {missed:?}, wrongly {extra:?}");
    assert!(
        missed_heard.is_empty() && extra_heard.is_empty(),
        "missed {missed_heard:?}, wrongly {extra_heard:?}"
    );
    assert_eq!(engine.project.state(), before, "it only reports");
    if !timed {
        one_pass_is_each_alone(&engine, &ids);
    }

    // One soloed: that, and nothing new because the rest is quiet.
    run(&engine, "mixer.set_solo", json!({ "id": ids["Lead Vocal"], "soloed": true })).unwrap();
    let (report, _) = asked(json!({ "listen": listen }));
    let all: Planted = [("solo_on", "Lead Vocal")].into_iter().chain(all).collect();
    let (_, missed, extra) = compared(&report, &ids, &all);
    println!("  with one soloed: missed {missed:?}, wrongly listed {extra:?}");
    assert!(
        missed.is_empty() && extra.is_empty(),
        "soloed: missed {missed:?}, wrongly {extra:?}"
    );
}

#[test]
fn every_planted_fault_is_found_and_nothing_that_is_meant() {
    trial(20, 2, 1, json!({ "from": 0.5, "to": 1.5 }), false);
}

#[test]
#[ignore = "integration: 250 tracks of 30 s, timed"]
fn a_mix_of_250_tracks_is_checked_in_seconds() {
    trial(206, 30, 3, json!({ "from": 5, "to": 25 }), true);
}

/// The other shape of a large song: 250 tracks of the same eight recordings,
/// which is all there is to say about it.
#[test]
#[ignore = "integration: 250 tracks of 30 s, timed"]
fn a_song_of_250_tracks_sharing_eight_recordings_is_checked_in_seconds() {
    let folder = tempfile::tempdir().unwrap();
    let mut song = Mix::new(folder.path(), 30, 3);
    for n in 0..250 {
        song.plays(&format!("Part {n}"), None, Some(&format!("Media/shared-{}.wav", n % 8)));
    }
    let (engine, ids) = song.open();
    for what in [json!({}), json!({ "listen": { "from": 5, "to": 25 } })] {
        let begun = Instant::now();
        let report = run(&engine, "mix_check.check_mix", what.clone()).unwrap().unwrap();
        println!("250 tracks, 750 items, asked {what}: {:.2?}", begun.elapsed());
        let listed = listed(&report, &ids);
        assert_eq!(listed.len(), 8, "one line for each recording");
        assert!(listed.iter().all(|(kind, _)| kind == "doubled"), "{listed:?}");
    }
}
