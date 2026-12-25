//! A song whose files aren't where it names them: found by name beside it
//! and in the album's other songs as it opens, the rest counted.

use std::path::{Path, PathBuf};

use super::studio_parts;
use crate::{Config, Engine, Output};
use audio_item::AudioItem;
use item::{Item, ItemAction, ItemId, KindValue};
use media_finding::{Finding, MediaFindingAction};
use project::{Project, ProjectState};
use track::{Track, TrackAction, TrackId};

fn engine() -> Engine {
    studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .unwrap()
}

fn wav(path: &Path, frames: usize) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for n in 0..frames {
        writer.write_sample((n % 1_000) as i16 * 16).unwrap();
    }
    writer.finalize().unwrap();
}

/// An item of each of `sources` on one track, as adding them.
fn playing(sources: &[&str]) -> Vec<project::ProjectAction> {
    let track = std::iter::once(
        TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Trigger"),
        }
        .into(),
    );
    let items = sources.iter().enumerate().map(|(n, source)| {
        let mut item = Item::new(ItemId(n as u64 + 1), TrackId(1), audio_item::KIND, n as f64, 1.0);
        item.data = AudioItem::new(*source).to_data();
        ItemAction::AddItem { item }.into()
    });
    track.chain(items).collect()
}

fn sources(engine: &Engine) -> Vec<String> {
    let mut found: Vec<(ItemId, String)> = engine
        .project
        .state()
        .items
        .all()
        .iter()
        .filter_map(|item| match item.data.get(audio_item::SOURCE) {
            Some(KindValue::Text(source)) => Some((item.id, source.clone())),
            _ => None,
        })
        .collect();
    found.sort_by_key(|(id, _)| id.0);
    found.into_iter().map(|(_, source)| source).collect()
}

/// An album of two songs. The one opened names a file of its own, one kept
/// in the other song by a folder that's gone, one in a folder of its own it
/// was moved from, and one that is nowhere.
struct Album {
    _root: tempfile::TempDir,
    song: PathBuf,
    beside: PathBuf,
    here: PathBuf,
}

const GONE: &str = "/gone/2026-10-08/set in stone/Media/Kick-001.wav";
const NOWHERE: &str = "/gone/2026-10-08/set in stone/Media/Lost.wav";

fn album() -> Album {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().canonicalize().unwrap();
    let beside = folder.join("set in stone/Media/Kick-001.wav");
    let here = folder.join("unbreakable/Media/takes/Vox.wav");
    wav(&folder.join("unbreakable/Media/Own.wav"), 48_000);
    wav(&beside, 48_000);
    wav(&here, 24_000);
    let maker = engine();
    maker
        .project
        .execute_all(playing(&["Media/Own.wav", GONE, "/gone/unbreakable/Media/Vox.wav", NOWHERE]))
        .unwrap();
    let state: ProjectState = maker.project.state();
    let song = folder.join("unbreakable/song.json");
    std::fs::write(&song, serde_json::to_string(&state).unwrap()).unwrap();
    Album {
        _root: root,
        song,
        beside,
        here,
    }
}

/// Every file found is played from where it is; the one nowhere is said, and
/// still named as it was.
#[test]
fn an_imported_song_plays_its_moved_files_from_where_they_are() {
    let album = album();
    let engine = engine();
    engine.open(&album.song).unwrap();
    assert_eq!(
        sources(&engine),
        [
            "Media/Own.wav",
            &album.beside.display().to_string(),
            &album.here.display().to_string(),
            NOWHERE
        ]
    );
    let (look, finding) = engine.media_finding_after(0).expect("it looked");
    assert_eq!((finding.found.len(), finding.missing.as_slice()), (2, &[NOWHERE.to_owned()][..]));
    assert_eq!(engine.media_finding_after(look), None, "each look is told once");
    assert_eq!(engine.imported_from().as_deref(), Some(album.song.as_path()));
}

/// Stems bounced together are one length, so one size: which of two was
/// meant isn't known, and the wrong one isn't played.
#[test]
fn two_stems_of_one_length_are_not_taken_for_each_other() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().canonicalize().unwrap();
    let (first, second) = (folder.join("song/first/Kick.wav"), folder.join("song/second/Kick.wav"));
    wav(&first, 48_000);
    wav(&second, 48_000);
    let mut other = std::fs::read(&second).unwrap();
    *other.last_mut().unwrap() ^= 1;
    std::fs::write(&second, &other).unwrap();
    let maker = engine();
    maker.project.execute_all(playing(&["/gone/Kick.wav"])).unwrap();
    let song = folder.join("song/song.json");
    std::fs::write(&song, serde_json::to_string(&maker.project.state()).unwrap()).unwrap();
    let opened = engine();
    opened.open(&song).unwrap();
    assert_eq!(sources(&opened), ["/gone/Kick.wav"], "left missing");

    // The same take twice is no guess.
    std::fs::copy(&first, &second).unwrap();
    let opened = engine();
    opened.open(&song).unwrap();
    assert_eq!(sources(&opened), [first.display().to_string()]);
}

/// A folder chosen finds the rest; a dry run says so and changes nothing.
#[test]
fn a_folder_chosen_finds_the_rest_and_a_dry_run_changes_nothing() {
    let album = album();
    let engine = engine();
    engine.open(&album.song).unwrap();
    let chosen = tempfile::tempdir().unwrap();
    let lost = chosen.path().canonicalize().unwrap().join("a/b/Lost.wav");
    wav(&lost, 100);
    let ask = |dry_run: bool| {
        let folder = Some(chosen.path().canonicalize().unwrap().display().to_string());
        let answer = engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action: MediaFindingAction::FindMissing { folder, dry_run }.into(),
            })
            .unwrap()
            .expect("an answer");
        serde_json::from_value::<Finding>(answer).unwrap()
    };
    let before = sources(&engine);
    assert_eq!(ask(true).found.len(), 1);
    assert_eq!(sources(&engine), before, "only said");
    let finding = ask(false);
    assert_eq!((finding.found.len(), finding.missing.len()), (1, 0));
    assert_eq!(sources(&engine)[3], lost.display().to_string());
    assert_eq!(ask(false), Finding::default(), "nothing is missing now");
}

/// A session shared with other people's copies isn't changed by opening it:
/// what's missing is only counted.
#[test]
fn a_session_opened_only_counts_what_is_missing() {
    let album = album();
    let folder = album.song.parent().unwrap().parent().unwrap().join("saved");
    {
        let engine = engine();
        engine.new_session(&folder).unwrap();
        engine.project.execute_all(playing(&[GONE])).unwrap();
        engine.save().unwrap();
    }
    let engine = engine();
    engine.open(&folder).unwrap();
    assert_eq!(sources(&engine), [GONE]);
    let (_, finding) = engine.media_finding_after(0).expect("it counted");
    assert_eq!((finding.found.len(), finding.missing.as_slice()), (0, &[GONE.to_owned()][..]));
    assert_eq!(engine.imported_from(), None);
}

/// A REAPER project saved on another computer: what its import finds by
/// the ends of the paths is counted with what is found by name.
#[test]
fn a_reaper_projects_files_are_counted_however_they_were_found() {
    let root = tempfile::tempdir().unwrap();
    let album = root.path().canonicalize().unwrap();
    wav(&album.join("other song/Media/A.wav"), 48_000);
    wav(&album.join("moved/other song/Media/B.wav"), 48_000);
    let song = album.join("song/song.rpp");
    std::fs::create_dir_all(song.parent().unwrap()).unwrap();
    let item = |n: usize, file: &str| {
        format!(
            "    <ITEM\n      POSITION {n}\n      LENGTH 1\n      NAME {n}\n      <SOURCE WAVE\n        FILE \"{file}\"\n      >\n    >\n"
        )
    };
    let items: String = [
        "/gone/other song/Media/A.wav",
        "/gone/other song/Media/B.wav",
        "/gone/other song/Media/C.wav",
    ]
    .iter()
    .enumerate()
    .map(|(n, file)| item(n, file))
    .collect();
    std::fs::write(
        &song,
        format!("<REAPER_PROJECT 0.1 \"7.0\" 1\n  TEMPO 120 4 4\n  <TRACK\n    NAME Trigger\n{items}  >\n>\n"),
    )
    .unwrap();
    let engine = engine();
    engine.open(&song).unwrap();
    let (_, finding) = engine.media_finding_after(0).expect("looked as it opened");
    let found: Vec<&str> = finding.found.iter().map(|found| found.from.as_str()).collect();
    assert_eq!(found.len(), 2, "{finding:?}");
    assert!(found.contains(&"/gone/other song/Media/A.wav") && found.contains(&"/gone/other song/Media/B.wav"));
    assert_eq!(finding.missing, ["/gone/other song/Media/C.wav"]);
}

/// Saved somewhere else, a song names a file that isn't there now by its
/// whole path where it was opened: found again when its disk is back.
#[test]
fn a_missing_file_is_still_named_where_it_was_after_a_save_elsewhere() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().canonicalize().unwrap();
    wav(&folder.join("Opened/Media/Own.wav"), 48_000);
    let maker = engine();
    maker.project.execute_all(playing(&["Media/Own.wav", "Media/Away.wav"])).unwrap();
    let song = folder.join("Opened/song.json");
    std::fs::write(&song, serde_json::to_string(&maker.project.state()).unwrap()).unwrap();
    let engine = engine();
    engine.open(&song).unwrap();
    let save = project_file::ProjectFileAction::SaveSession {
        to: Some(folder.join("Saved").display().to_string()),
    };
    engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::ProjectFile(save),
        })
        .unwrap();
    let whole = |name: &str| folder.join("Opened/Media").join(name).display().to_string();
    assert_eq!(sources(&engine), [whole("Own.wav"), whole("Away.wav")]);
}
