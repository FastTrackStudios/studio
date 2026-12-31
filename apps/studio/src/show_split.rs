//! `studio split-show <show> <folder> [--replace]`: a show kept as one
//! project (an Ableton Live set, or any other program's Open takes), made a
//! session a song in `<folder>`:
//!
//! ```text
//! <folder>/<song>/<song>.session
//! ```
//!
//! A song runs from the marker named for it to the next `SONG END`, else to
//! the next song's marker, else to the show's end (`ableton::setlist`, as
//! `AbleSet` reads a set). The show is organised once and each song cut
//! from it from its own zero, with every track, its markers and its tempo
//! (`setlist_import::show::cut`). The show is only read, and its media
//! played where it is. Run again, a session worked on since is kept, unless
//! `--replace`.
//!
//! Old Studio's `engine-project/src/show.rs`. A set planned in a vault's
//! note is `studio import-setlist --show` (`crate::setlist_import`).

use std::{
    collections::BTreeSet,
    fmt::Write as _,
    path::{Path, PathBuf},
};

use ableton::{setlist::songs_in, types::Locator};
use project_import::ImportSource;
use setlist::Part;
use setlist_import::{plan::folder_name, sections, session, show};

use crate::setlist_import::{organised, write_session};

const USAGE: &str = "studio split-show <show: another program's project> <folder> [--replace]";

/// What the command was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub show: PathBuf,
    pub to: PathBuf,
    pub replace: bool,
}

impl Options {
    /// # Errors
    ///
    /// What's missing or not understood, with the usage.
    pub fn parse(args: &[String]) -> Result<Options, String> {
        let (flags, paths): (Vec<&String>, Vec<&String>) = args.iter().partition(|arg| arg.starts_with("--"));
        if let Some(unknown) = flags.iter().find(|flag| **flag != "--replace") {
            return Err(format!("{unknown}? {USAGE}"));
        }
        let [show, to] = paths[..] else { return Err(USAGE.into()) };
        Ok(Options {
            show: show.into(),
            to: to.into(),
            replace: !flags.is_empty(),
        })
    }
}

/// Split as `options` says. Gives the report, a line a thing.
///
/// # Errors
///
/// The show doesn't read or marks no songs, or a song can't be written.
pub fn run(options: &Options) -> Result<String, String> {
    let named = options.show.display();
    let failed = |why: &dyn std::fmt::Display| format!("{named}: {why}");
    let text = match ImportSource::of(&options.show) {
        None => return Err(failed(&"not a project Studio imports")),
        Some(ImportSource::Reaper) => std::fs::read_to_string(&options.show).map_err(|why| failed(&why))?,
        Some(_) => daw_convert::convert_to_rpp(&options.show.to_string_lossy()).map_err(|why| failed(&why))?,
    };
    let folder = options.show.parent().unwrap_or(Path::new("."));
    let imported = session::from_rpp_finding(&text, folder, &|path| path.exists()).map_err(|why| failed(&why))?;
    let (project, carded) = show::with_cards(&imported.project, &show::cards(&text));
    let (project, notes) = organised(&project)?;

    // Its markers are in seconds: beats, at 60 a minute.
    let markers: Vec<Locator> = project
        .marks
        .markers()
        .iter()
        .map(|marker| Locator {
            time: marker.at,
            name: marker.name.clone(),
        })
        .collect();
    let end = project
        .items
        .all()
        .iter()
        .map(|item| item.position + item.length)
        .fold(0.0, f64::max);
    let songs = songs_in(&markers, 60.0, &[], end);
    if songs.is_empty() {
        return Err(failed(&"no songs: mark each with a marker of its name, and its end with SONG END"));
    }

    let mut report = String::new();
    let _ = writeln!(report, "{named}: {} songs, {carded} section cards", songs.len());
    for note in &notes {
        let _ = writeln!(report, "  {note}");
    }
    for entry in &imported.not_carried {
        let _ = writeln!(report, "  not carried: {entry}");
    }
    let mut taken = BTreeSet::new();
    for song in &songs {
        let part = Part {
            start: song.start_seconds,
            end: song.end_seconds,
        };
        let (cut, _) = sections::coloured(&show::cut(&project, part, &song.name));
        let folder = free_name(&folder_name(&song.name), &mut taken);
        let _ = writeln!(
            report,
            "\n{} ({:.3} to {:.3} s): {} items, {} sections",
            song.name,
            part.start,
            part.end,
            cut.items.all().len(),
            cut.marks.regions().len()
        );
        write_session(&options.to, &folder, &cut, options.replace, &mut report)?;
    }
    Ok(report)
}

/// `name`, or the first of `name 2`, `name 3`… not taken: a set can play a
/// song twice.
fn free_name(name: &str, taken: &mut BTreeSet<String>) -> String {
    let free = std::iter::once(name.to_owned())
        .chain((2..).map(|n| format!("{name} {n}")))
        .find(|name| !taken.contains(&name.to_lowercase()))
        .expect("the names don't run out");
    taken.insert(free.to_lowercase());
    free
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOW: &str = r#"<REAPER_PROJECT 0.1 "7.0/x64" 0
  TEMPO 120 4 4 0
  MARKER 1 0 "Harbour" 0
  MARKER 2 4 "> Verse" 0
  MARKER 3 10 "SONG END" 0
  MARKER 4 12 "Lantern" 0
  MARKER 5 20 "Harbour" 0
  <TRACK
    NAME Reference
    <ITEM
      POSITION 1
      LENGTH 23
      NAME all
      <SOURCE WAVE
        FILE "all.wav"
      >
    >
  >
>
"#;

    fn options(show: &Path, to: &Path) -> Options {
        Options {
            show: show.into(),
            to: to.into(),
            replace: false,
        }
    }

    #[test]
    fn a_show_is_a_session_a_song_from_its_own_zero() {
        let dir = tempfile::tempdir().unwrap();
        let (file, to) = (dir.path().join("Show.rpp"), dir.path().join("Songs"));
        std::fs::write(&file, SHOW).unwrap();
        let report = run(&options(&file, &to)).unwrap();
        assert!(report.contains("3 songs"), "{report}");
        for (name, start, length) in [("Harbour", 1.0, 9.0), ("Lantern", 0.0, 8.0), ("Harbour 2", 0.0, 4.0)] {
            let text = std::fs::read_to_string(to.join(name).join(format!("{name}.session"))).unwrap();
            let song = session_text::from_text(&text).unwrap();
            // Beside what organising a show adds.
            let mut audio = song.items.all().iter().filter(|item| item.kind == audio_item::KIND);
            let (Some(item), None) = (audio.next(), audio.next()) else {
                panic!("{name}: {text}")
            };
            assert!(
                (item.position - start).abs() < 1e-9 && (item.length - length).abs() < 1e-9,
                "{name}: {} for {}",
                item.position,
                item.length
            );
            assert!(song.marks.markers().iter().any(|mark| mark.name == "SONGEND"), "{name}");
        }
        assert_eq!(std::fs::read_to_string(&file).unwrap(), SHOW, "only read");

        // Worked on since: kept, and said.
        let lantern = to.join("Lantern/Lantern.session");
        std::fs::write(&lantern, "worked on").unwrap();
        assert!(run(&options(&file, &to)).unwrap().contains("KEPT"));
        assert_eq!(std::fs::read_to_string(&lantern).unwrap(), "worked on");
    }

    #[test]
    fn a_live_sets_songs_are_split_too() {
        let dir = tempfile::tempdir().unwrap();
        let fixtures =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../features/project/convert/daw-convert-ableton/tests/fixtures/ableton");
        let mut sets = std::fs::read_dir(fixtures).unwrap().map(|entry| entry.unwrap().path());
        let split = sets.any(|set| {
            let marked = !ableton::setlist::songs(&ableton::read_live_set(&set).unwrap()).is_empty();
            let songs = run(&options(&set, &dir.path().join(set.file_stem().unwrap())));
            assert_eq!(songs.is_ok(), marked, "{}: {songs:?}", set.display());
            marked
        });
        assert!(split, "no set with a song marked");
    }

    #[test]
    fn a_show_with_no_songs_or_of_no_known_kind_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let empty = dir.path().join("Empty.rpp");
        std::fs::write(&empty, "<REAPER_PROJECT 0.1 \"7.0\" 0\n>\n").unwrap();
        assert!(run(&options(&empty, dir.path())).unwrap_err().contains("SONG END"));
        assert!(
            run(&options(Path::new("notes.txt"), dir.path()))
                .unwrap_err()
                .contains("not a project")
        );
    }

    #[test]
    fn the_command_takes_a_show_and_a_folder() {
        let args = |text: &str| -> Vec<String> { text.split(' ').map(str::to_owned).collect() };
        let asked = Options::parse(&args("show.als out --replace")).unwrap();
        assert_eq!((asked.show, asked.to, asked.replace), ("show.als".into(), "out".into(), true));
        assert!(Options::parse(&args("show.als")).is_err());
        assert!(Options::parse(&args("show.als out --loud")).unwrap_err().starts_with("--loud?"));
    }
}
