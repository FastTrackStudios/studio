#[path = "../rebuild/mod.rs"]
mod rebuild;

use std::collections::BTreeSet;

use super::*;

/// The committed fixture opens with no audio anywhere: Unbreakable's
/// tracks and items, its sections, and peaks for every file an active take
/// plays (the middle and coarse levels).
#[test]
fn the_committed_fixture_opens_and_every_played_file_has_its_peaks() {
    let project = project();
    assert_eq!(project.tracks.all().len(), 144, "the band's 139, then the keys and synths");
    assert_eq!(project.items.all().len(), 25_367);
    assert_eq!(project.tempo.bpm, 160.0);
    let sections: Vec<&str> = project.marks.regions().iter().filter(|region| region.lane == Some(1)).map(|region| region.name.as_str()).collect();
    assert_eq!(sections.first(), Some(&"IN"));
    assert_eq!(sections.last(), Some(&"OUT"));
    let played = played_media(&project);
    assert_eq!(played.len(), 143);
    for id in &played {
        let peaks = peaks(id).unwrap_or_else(|| panic!("{id} has its peaks"));
        assert_eq!(peaks.levels.len(), 2, "{id}: the middle and coarse levels");
        assert!(peaks.levels.iter().all(|level| !level.pairs.is_empty()), "{id}");
    }
    assert!(peaks("Media/no such file.wav").is_none());
}

/// The kit's own tracks are there with their comps: every kit mic's edit
/// (1,402 slices) on its own track.
#[test]
fn the_drum_edit_is_there_mic_by_mic() {
    let project = project();
    let named = |name: &str| project.tracks.all().iter().filter(|track| track.name == name).map(|track| track.id).collect::<Vec<_>>();
    for mic in ["In", "Out", "Top", "Bottom", "T1", "T2", "T3", "T4", "OHs", "Hi Hat", "Ride", "Rooms"] {
        let track = *named(mic).first().unwrap_or_else(|| panic!("a track {mic}"));
        assert_eq!(project.items.on(track).count(), 1_402, "{mic}");
    }
}

/// A peak file's path keeps the id's folders, its `..` dropped.
#[test]
fn a_peak_file_is_kept_under_its_media_id() {
    let folder = Path::new("/f");
    assert_eq!(peaks_path(folder, "Media/Kick.wav"), Path::new("/f/Peaks/Media/Kick.wav.reapeaks"));
    assert_eq!(peaks_path(folder, "../set in stone/Media/44-In.wav"), Path::new("/f/Peaks/set in stone/Media/44-In.wav.reapeaks"));
}

/// On a machine with the source, the committed fixture is what the
/// importer makes of it today, byte for byte; elsewhere this says why it
/// didn't look. (About a minute: it copies and opens a 455 MB session.)
#[test]
fn the_committed_fixture_is_what_the_importer_makes_today() {
    let source = rebuild::source();
    if !source.is_file() {
        eprintln!("skipped: the golden source isn't on this machine ({}); set {SOURCE_ENV} to check against it", source.display());
        return;
    }
    let scratch = std::env::temp_dir().join(format!("golden-check-{}", std::process::id()));
    let built = rebuild::rebuild(&source, &scratch);
    let _ = std::fs::remove_dir_all(&scratch);
    let built = built.unwrap_or_else(|why| panic!("{why}"));
    let committed = session_text_in(&fixture_folder()).expect("the committed session text");
    assert!(built.text == committed, "the session text differs from the importer's: run `just golden` and look at what changed");
    let harmony = std::fs::read_to_string(fixture_folder().join(rebuild::harmony::FILE)).expect("the committed harmony");
    assert!(built.harmony == harmony, "the harmony differs: run `just golden`");
    for (id, bytes) in &built.peaks {
        let committed = std::fs::read(peaks_path(&fixture_folder(), id)).unwrap_or_default();
        assert!(*bytes == committed, "{id}'s peaks differ: run `just golden`");
    }
}

/// The keys and synths: tracks in their folders, an item a section where
/// each plays, the built-in synth with its patch named and awaiting a pack,
/// and the lanes the MIDI editor shows (velocities, the pedal, the mod
/// wheel, the filter).
#[test]
fn the_keys_and_synths_are_midi_with_their_lanes() {
    use midi_item::{Body, Message, MidiItem};
    let project = project();
    let named = |name: &str| project.tracks.all().iter().find(|track| track.name == name).unwrap_or_else(|| panic!("a track {name}")).clone();
    let (keys, synth) = (named("Keys"), named("Synth"));
    for (part, folder, patch) in [("Piano", &keys, "Grand Piano"), ("Pad", &synth, "Warm Pad"), ("Arp", &synth, "Pluck Arp")] {
        let track = named(part);
        assert_eq!(track.parent, Some(folder.id), "{part} is in its folder");
        let chain = project.effects.chain(effect_chains::Owner::Track(track.id)).unwrap_or_else(|| panic!("{part} has its instrument"));
        let block = &chain.lanes[0].blocks[0];
        assert_eq!(block.kind, signal::BlockKind::Signal("synth".into()));
        assert_eq!(block.name, format!("{patch} {}", rebuild::AWAITING));
    }
    let contents = |part: &str| -> Vec<MidiItem> {
        let track = named(part).id;
        project.items.on(track).map(|item| MidiItem::from_data(&item.data).expect("a MIDI item")).collect()
    };
    let controllers = |items: &[MidiItem], number: u8| -> usize {
        items.iter().flat_map(|item| item.events.values()).filter(|event| matches!(event.body, Body::Channel { message: Message::Controller { controller, .. }, .. } if controller == number)).count()
    };
    let (piano, pad, arp) = (contents("Piano"), contents("Pad"), contents("Arp"));
    use rebuild::keys::{Kind, kind, sections};
    let kinds: Vec<Kind> = sections(&project).iter().map(|(name, ..)| kind(name)).collect();
    assert_eq!(kinds.len(), 14, "IN to OUT");
    assert_eq!(pad.len(), 14, "the pad plays every section");
    assert_eq!(piano.len(), kinds.iter().filter(|kind| **kind != Kind::Solo).count(), "the piano sits out the solos");
    assert_eq!(arp.len(), kinds.iter().filter(|kind| matches!(kind, Kind::Chorus | Kind::Solo | Kind::Outro)).count(), "the arp: the choruses, the solos, the outro");
    assert!(controllers(&piano, 64) > 300, "a pedal change a bar");
    assert!(controllers(&pad, 1) >= 42, "the mod wheel, three points a section");
    assert!(controllers(&arp, 74) >= 18, "the filter");
    let velocities: BTreeSet<u8> = piano.iter().flat_map(|item| item.notes.values().map(|note| note.velocity)).collect();
    assert!(velocities.len() > 10, "velocities vary: {velocities:?}");
    assert!(piano.iter().all(|item| item.events.values().any(|event| event.body == Body::Key { sharps: -1, minor: true })), "each item says D minor");
}

/// The harmony reads back as it was written, and D minor's chords are
/// what its scale builds.
#[test]
fn the_harmony_reads_as_it_was_written() {
    use rebuild::harmony::{Quality, from_text, in_d_minor, to_text};
    let chords = vec![in_d_minor(2), in_d_minor(10), in_d_minor(7), in_d_minor(0), in_d_minor(1), in_d_minor(4)];
    assert_eq!(chords.iter().map(|chord| chord.name()).collect::<Vec<_>>(), ["Dm", "Bb", "Gm", "C", "Am", "Edim"], "C# is the dominant's");
    assert_eq!(from_text(&to_text(&chords)).unwrap(), chords);
    assert_eq!(in_d_minor(3).quality, Quality::Minor, "E flat, off the scale, is read as its neighbour's chord");
    let committed = std::fs::read_to_string(fixture_folder().join(rebuild::harmony::FILE)).expect("the committed harmony");
    assert_eq!(from_text(&committed).unwrap().len(), rebuild::harmony::bars());
}
