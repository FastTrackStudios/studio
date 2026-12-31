//! A set collected on one computer and brought in on another (#1022): two
//! engines, each with folders of its own.

use package::{BroughtIn, Checked, Collected, Found, NeedKind, PackageError, Place};
use serde_json::json;

use super::within::{hear, sectioned};
use super::*;

/// An engine with songs and setlists of its own.
fn computer() -> (Engine, tempfile::TempDir, Folders) {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    (engine(), root, folders)
}

fn ask<T: serde::de::DeserializeOwned>(engine: &Engine, call: serde_json::Value) -> T {
    serde_json::from_value(by_name(engine, call).unwrap().expect("an answer")).unwrap()
}

/// `One`, one of its recordings outside its folder and a plug-in nobody
/// has on it, and `Two`, in a set with a song that isn't here.
fn a_set() -> (Engine, tempfile::TempDir, Folders) {
    let (engine, root, folders) = computer();
    for (name, level) in [("Two", 0.25), ("One", 0.5)] {
        sectioned(&engine, &folders.songs, name, Some(level));
    }
    let outside = root.path().join("Sample drive/pad.wav");
    write_wav(&outside, 0.125, 7 * RATE);
    let run = |call| by_name(&engine, call).unwrap();
    run(json!({"action": "add_track", "track": {"id": 2, "name": "Pad"}}));
    run(
        json!({"action": "add_item", "item": {"id": 2, "track": 2, "kind": "audio", "position": 0.0, "length": 7.0, "data": {"source": outside}}}),
    );
    let block = signal::Block::new(
        "9",
        signal::BlockKind::from_processor(&plugin_host::PluginId::parse("clap:com.example.reverb").unwrap(), "Reverb"),
    );
    use project::Project as _;
    let add = signal::ChainAction::AddBlock {
        layer: signal::MAIN.into(),
        block,
        at: None,
    };
    engine
        .project
        .execute(
            effect_chains::EffectsAction {
                owner: effect_chains::Owner::Track(track::TrackId(2)),
                action: add,
            }
            .into(),
        )
        .unwrap();
    engine.save().unwrap();
    engine.open_setlists(folders.clone());
    run(json!({"action": "create_setlist", "id": "gig", "name": "Gig"}));
    for song in ["one", "two"] {
        run(json!({"action": "add_entry", "setlist": "gig", "piece": {"kind": "song", "song": song}}));
    }
    (engine, root, folders)
}

/// The names of what isn't in a package.
fn named(left_out: &[Found]) -> Vec<(NeedKind, &str, &str)> {
    left_out
        .iter()
        .map(|found| (found.need.kind, found.need.written.as_str(), found.need.wanted_by[0].as_str()))
        .collect()
}

#[test]
fn a_set_collected_is_brought_in_and_plays_where_nothing_of_it_was() {
    for zip in [false, true] {
        let (engine, root, _) = a_set();
        let to = root.path().join("Out");
        let collect = json!({"action": "collect", "setlist": "gig", "to": to, "zip": zip});
        let made: Collected = ask(&engine, collect.clone());
        assert_eq!((made.songs, made.not_here.len()), (2, 0));
        assert_eq!(named(&made.left_out), [(NeedKind::PlugIn, "clap:com.example.reverb", "Pad")]);
        assert_eq!(std::fs::read_dir(&to).unwrap().count(), 1, "nothing left lying about");
        let again = by_name(&engine, collect).unwrap_err();
        assert!(
            matches!(again, actions::Refusal::Package(PackageError::AlreadyThere { .. })),
            "{again:?}"
        );
        let checked: Checked = ask(&engine, json!({"action": "check_package", "at": made.path}));
        assert!(checked.is_whole() && checked.whole > 4, "{checked:?}");

        // Taken to another computer, and everything of the first one gone.
        let (other, there, folders) = computer();
        other.open_setlists(folders.clone());
        let carried = there.path().join(if zip { "Gig.zip" } else { "Gig" });
        std::fs::rename(&made.path, &carried).unwrap();
        drop(engine);
        drop(root);
        let brought: BroughtIn = ask(&other, json!({"action": "bring_in", "at": carried}));
        assert_eq!((brought.songs.len(), brought.already.len()), (2, 0));
        assert!(brought.setlist.is_some());
        assert_eq!(named(&brought.left_out).len(), 1);
        let run = |call| by_name(&other, call).unwrap();
        run(json!({"action": "open_setlist", "setlist": "gig"}));
        run(json!({"action": "set_metronome", "on": false}));
        run(json!({"action": "play_setlist"}));
        let heard = hear(&other, 1.0);
        let level = heard[heard.len() / 2];
        assert!(
            (level - 0.625).abs() < 0.01,
            "both recordings play, the one from outside too: {level}"
        );
        let needs: Vec<Found> = ask(&other, json!({"action": "get_needs"}));
        let here: Vec<_> = needs.iter().map(|found| (found.need.kind, found.place == Place::Here)).collect();
        assert_eq!(
            here,
            [(NeedKind::Recording, true), (NeedKind::Recording, true), (NeedKind::PlugIn, false)],
            "{needs:?}"
        );

        // Once more: what's there stays.
        let again: BroughtIn = ask(&other, json!({"action": "bring_in", "at": carried}));
        assert_eq!((again.songs.len(), again.already.len(), again.setlist), (0, 3, None));
    }
}

#[test]
fn a_song_is_collected_alone_with_what_it_lacks_said_and_only_read() {
    let (engine, root, folders) = a_set();
    let before = std::fs::read(folders.songs.join("One/One.session")).unwrap();
    let refused = by_name(&engine, json!({"action": "collect", "to": folders.songs.join("One")})).unwrap_err();
    assert!(
        matches!(refused, actions::Refusal::Package(PackageError::AmongTheSongs { .. })),
        "{refused:?}"
    );
    std::fs::remove_file(root.path().join("Sample drive/pad.wav")).unwrap();
    let made: Collected = ask(&engine, json!({"action": "collect", "to": root.path().join("Out")}));
    assert_eq!(made.songs, 1);
    let kinds: Vec<_> = made.left_out.iter().map(|found| (found.need.kind, found.place.clone())).collect();
    assert!(
        matches!(
            &kinds[..],
            [(NeedKind::Recording, Place::Missing { .. }), (NeedKind::PlugIn, Place::Named)]
        ),
        "{kinds:?}"
    );
    assert_eq!(std::fs::read(folders.songs.join("One/One.session")).unwrap(), before);
    assert!(!root.path().join("Out/One/Songs/Two").exists());
}
