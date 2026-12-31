use alloc::string::ToString;
use alloc::{format, vec, vec::Vec};

use effect_chains::EffectsAction;
use item::{ItemAction, ItemId};
use project::ProjectAction;
use signal::{Block, ChainAction, MAIN};
use track::{Track, TrackAction, TrackId};

use super::*;

fn block(id: u64, processor: &str, name: &str) -> Block {
    let processor = plugin_host::PluginId::parse(processor).expect("format:id");
    let mut block = Block::new(id.to_string(), BlockKind::from_processor(&processor, name));
    block.name = name.into();
    block
}

fn add(owner: Owner, block: Block) -> ProjectAction {
    let action = ChainAction::AddBlock {
        layer: MAIN.into(),
        block,
        at: None,
    };
    ProjectAction::Effects(EffectsAction { owner, action })
}

/// Two tracks playing one recording and one of their own, a plug-in on both
/// and the master, a sampler's pack and an amp's capture.
fn song() -> ProjectState {
    let mut actions: Vec<ProjectAction> = Vec::new();
    for (id, name) in [(1, "Keys"), (2, "Guitar ")] {
        actions.push(
            TrackAction::AddTrack {
                track: Track::new(TrackId(id), name),
            }
            .into(),
        );
    }
    for (id, track, source) in [
        (1, 1, "Media/keys.wav"),
        (2, 2, "/elsewhere/keys.wav"),
        (3, 1, "Media/keys.wav"),
        (4, 2, "Media/keys.wav"),
    ] {
        let item = audio_item::AudioItem::new(source).item(ItemId(id), TrackId(track), 0.0, 1.0);
        actions.push(ItemAction::AddItem { item }.into());
    }
    let sampler = Block {
        state: Some("/Sounds/Piano.signalpack".into()),
        ..block(12, "fts:sampler", "Piano")
    };
    let amp = Block {
        asset: Some(signal::AssetRef::path("rig-library:models/clean.nam")),
        state: Some(r#"{"path": "a/b"}"#.into()),
        ..block(13, "fts:nam", "Amp")
    };
    for (owner, block) in [
        (Owner::Track(TrackId(1)), sampler),
        (Owner::Track(TrackId(1)), block(10, "clap:com.example.reverb", "Reverb")),
        (Owner::Track(TrackId(2)), amp),
        (Owner::Master, block(11, "clap:com.example.reverb", "Reverb")),
    ] {
        actions.push(add(owner, block));
    }
    ProjectState::default().apply_all(&actions).expect("a song")
}

#[test]
fn a_songs_needs_are_each_named_once_with_who_wants_them() {
    let needs = needs_of(&song());
    let said: Vec<_> = needs
        .iter()
        .map(|need| (need.kind, need.name.as_str(), need.written.as_str(), need.wanted_by.join(", ")))
        .collect();
    assert_eq!(
        said,
        [
            (NeedKind::Recording, "keys.wav", "/elsewhere/keys.wav", "Guitar".to_string()),
            (NeedKind::Recording, "keys.wav", "Media/keys.wav", "Keys, Guitar".to_string()),
            (NeedKind::PlugIn, "Reverb", "clap:com.example.reverb", "Keys, Master".to_string()),
            (
                NeedKind::Instrument,
                "Piano.signalpack",
                "/Sounds/Piano.signalpack",
                "Keys".to_string()
            ),
            (NeedKind::Model, "clean.nam", "rig-library:models/clean.nam", "Guitar".to_string()),
        ]
    );
    assert_eq!(
        needs.iter().map(|need| need.blocks.join(" ")).collect::<Vec<_>>(),
        ["", "", "10 11", "12", "13"]
    );
    assert_eq!(needs_of(&ProjectState::default()), []);
}

fn packed(path: &str) -> PackedFile {
    PackedFile {
        path: path.into(),
        bytes: 4,
        blake3: format!("hash of {path}"),
    }
}

#[test]
fn a_check_names_what_is_gone_and_what_is_changed() {
    let manifest = Manifest {
        files: vec![
            packed("Songs/One/One.session"),
            packed("Songs/One/media/a.wav"),
            packed("Songs/One/media/b.wav"),
        ],
        ..Manifest::default()
    };
    let as_packed = |file: &PackedFile| Some((file.bytes, file.blake3.clone()));
    let whole = manifest.check(as_packed);
    assert!(whole.is_whole());
    assert_eq!((whole.whole, manifest.bytes()), (3, 12));
    let checked = manifest.check(|file| match file_name(&file.path) {
        "a.wav" => None,
        "b.wav" => Some((4, "another".into())),
        _ => as_packed(file),
    });
    assert!(!checked.is_whole());
    assert_eq!(
        (checked.whole, checked.missing, checked.changed),
        (
            1,
            vec!["Songs/One/media/a.wav".to_string()],
            vec!["Songs/One/media/b.wav".to_string()]
        )
    );
}

#[test]
fn what_two_songs_both_lack_is_said_once() {
    let found = |written: &str, place| Found {
        need: Need {
            kind: NeedKind::PlugIn,
            name: "Reverb".into(),
            written: written.into(),
            wanted_by: vec!["Keys".into()],
            blocks: Vec::new(),
        },
        place,
    };
    let song = |needs| PackedSong {
        title: "One".into(),
        folder: "Songs/One".into(),
        needs,
    };
    let manifest = Manifest {
        songs: vec![
            song(vec![found("a", Place::Named), found("b", Place::Here)]),
            song(vec![found("a", Place::Named)]),
        ],
        ..Manifest::default()
    };
    let out: Vec<_> = manifest.left_out().iter().map(|found| found.need.written.as_str()).collect();
    assert_eq!(out, ["a"]);
}

#[test]
fn two_names_differing_by_case_are_refused() {
    assert_eq!(same_name(["Media/a.wav", "Media/b.wav"]), None);
    assert_eq!(
        same_name(["Media/Kick.wav", "Media/b.wav", "Media/kick.wav"]),
        Some(PackageError::SameName {
            one: "Media/Kick.wav".into(),
            other: "Media/kick.wav".into(),
        })
    );
}

#[test]
fn a_path_out_of_the_package_is_no_path() {
    for (path, inside) in [
        ("Songs/One/One.session", true),
        ("Songs/Caf\u{65}\u{301}/a b.wav", true),
        ("../One.session", false),
        ("Songs/../../a", false),
        ("/etc/a", false),
        ("C:/a", false),
        ("Songs\\..\\a", false),
        ("", false),
    ] {
        assert_eq!(stays_inside(path), inside, "{path}");
    }
    assert_eq!(
        (file_name("C:\\Media\\a.wav"), file_name("Media/a.wav"), file_name("a.wav")),
        ("a.wav", "a.wav", "a.wav")
    );
}
