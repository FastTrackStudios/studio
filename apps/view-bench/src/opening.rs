//! The command line, and the desk it opens: a fixture by name, or a
//! session's file read with the contracts' own readers. Reading files is
//! handed in, so this is tested with plain strings.

use std::path::{Path, PathBuf};

use project::ProjectState;
use view_fixtures::{Desk, Fixture};
use view_shell::View;

const USAGE: &str = "view-bench <arrangement | mixer | progress | transport | video | signal> [--fixture <empty | one-track | song | stress | guitar | vocal | synth>] \
                     [--session <folder | file.session | file.rpp>] [--windowed] [--headless [--frames <n>]]";

/// What to show.
#[derive(Debug, Clone, PartialEq)]
pub enum From {
    Fixture(String),
    Session(PathBuf),
}

impl From {
    pub fn label(&self) -> String {
        match self {
            From::Fixture(name) => format!("fixture {name}"),
            From::Session(path) => path.display().to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub view: View,
    pub from: From,
    pub headless: bool,
    /// Frames drawn headless: two seconds at 60 Hz unless given.
    pub frames: u32,
    /// A window of its own rather than the whole screen.
    pub windowed: bool,
}

impl Options {
    pub fn parse(args: &[String]) -> Result<Options, String> {
        let mut view = None;
        let mut from = From::Fixture("song".into());
        let (mut headless, mut frames, mut windowed) = (false, 120, false);
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--fixture" => {
                    let name = args
                        .next()
                        .ok_or(format!("--fixture takes one of {}", view_fixtures::NAMES.join(", ")))?;
                    from = From::Fixture(name.clone());
                }
                "--session" => from = From::Session(PathBuf::from(args.next().ok_or("--session takes a folder, a .session or a .rpp")?)),
                "--headless" => headless = true,
                "--windowed" => windowed = true,
                "--frames" => frames = args.next().and_then(|n| n.parse().ok()).ok_or("--frames takes a number")?,
                "-h" | "--help" => return Err(USAGE.into()),
                flag if flag.starts_with("--") => return Err(format!("{flag}? {USAGE}")),
                name => view = Some(View::parse(name).ok_or(format!("no view called {name}: {USAGE}"))?),
            }
        }
        Ok(Options {
            view: view.ok_or(USAGE)?,
            from,
            headless,
            frames,
            windowed,
        })
    }
}

/// The desk `from` names. `read` reads a file, `list` a folder.
pub fn desk(
    from: &From,
    read: &dyn Fn(&Path) -> std::io::Result<String>,
    list: &dyn Fn(&Path) -> std::io::Result<Vec<PathBuf>>,
) -> Result<Desk, String> {
    let fixture = match from {
        From::Fixture(name) => {
            view_fixtures::named(name).ok_or(format!("no fixture called {name}: {}", view_fixtures::NAMES.join(", ")))?
        }
        From::Session(path) => session(path, read, list)?,
    };
    Ok(Desk::new(fixture))
}

/// A folder's `.session` text, a `.session` file, or a REAPER project, as a fixture.
#[cfg(feature = "session")]
fn session(
    path: &Path,
    read: &dyn Fn(&Path) -> std::io::Result<String>,
    list: &dyn Fn(&Path) -> std::io::Result<Vec<PathBuf>>,
) -> Result<Fixture, String> {
    let file = match path.extension().and_then(|ext| ext.to_str()) {
        Some("session" | "rpp" | "RPP") => path.to_path_buf(),
        // A folder: its `.session` text (its history is the engine's to open).
        _ => list(path)
            .map_err(|why| format!("{}: {why}", path.display()))?
            .into_iter()
            .find(|file| file.extension().is_some_and(|ext| ext == "session"))
            .ok_or(format!("{} has no .session text: `engine save` writes one", path.display()))?,
    };
    let text = read(&file).map_err(|why| format!("{}: {why}", file.display()))?;
    let actions = if file.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("rpp")) {
        let parsed = rpp::parse_rpp_file(&text).map_err(|why| format!("{}: {why}", file.display()))?;
        let project = rpp::ReaperProject::from_rpp_project(&parsed).map_err(|why| format!("{}: {why}", file.display()))?;
        rpp_to_project::open(&project).actions
    } else {
        session_text::import(&text, &ProjectState::default()).map_err(|why| format!("{}: {why}", file.display()))?
    };
    let project = ProjectState::default()
        .apply_all(&actions)
        .map_err(|why| format!("{}: {why}", file.display()))?;
    Ok(Fixture {
        name: "session",
        project,
        timeline: timeline::Timeline::default(),
        people: Vec::new(),
    })
}

#[cfg(not(feature = "session"))]
fn session(
    path: &Path,
    _: &dyn Fn(&Path) -> std::io::Result<String>,
    _: &dyn Fn(&Path) -> std::io::Result<Vec<PathBuf>>,
) -> Result<Fixture, String> {
    Err(format!("{}: built without `session`", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn a_view_and_a_fixture() {
        let options = Options::parse(&args("arrangement --fixture stress")).expect("parses");
        assert_eq!((options.view, options.from), (View::Arrangement, From::Fixture("stress".into())));
        assert_eq!(
            Options::parse(&args("mixer")).expect("parses").from,
            From::Fixture("song".into()),
            "song unless told"
        );
        assert!(!options.windowed, "the whole screen unless told");
        assert!(Options::parse(&args("arrangement --windowed")).expect("parses").windowed);
    }

    #[test]
    fn no_view_or_an_unknown_one_is_refused() {
        assert!(Options::parse(&[]).is_err());
        assert!(Options::parse(&args("piano-roll")).is_err());
        assert!(Options::parse(&args("arrangement --zoom")).is_err());
    }

    fn nothing(_: &Path) -> std::io::Result<String> {
        Err(std::io::ErrorKind::NotFound.into())
    }

    fn empty(_: &Path) -> std::io::Result<Vec<PathBuf>> {
        Ok(Vec::new())
    }

    #[test]
    fn every_fixture_opens_and_an_unknown_one_doesnt() {
        for name in view_fixtures::NAMES {
            desk(&From::Fixture(name.into()), &nothing, &empty).expect("a fixture opens");
        }
        assert!(desk(&From::Fixture("nope".into()), &nothing, &empty).is_err());
    }

    #[test]
    fn a_session_text_opens_as_the_project_it_describes() {
        let song = view_fixtures::song().project;
        let text = session_text::to_text(&song);
        let read = |_: &Path| Ok(text.clone());
        let list = |_: &Path| Ok(vec![PathBuf::from("Song/Song.session")]);
        let desk = desk(&From::Session("Song".into()), &read, &list).expect("opens");
        assert_eq!(desk.project().tracks.len(), song.tracks.len());
        assert_eq!(desk.project().items.all().len(), song.items.all().len());
    }

    #[test]
    fn a_folder_without_session_text_says_how_to_get_one() {
        let refused = desk(&From::Session("Song".into()), &nothing, &empty).expect_err("no text");
        assert!(refused.contains("engine save"), "{refused}");
    }
}
