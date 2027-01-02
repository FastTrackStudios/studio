//! `session bounce`: the open song, songs by name or a whole set made into
//! files from the command line, followed to the end, with what each file
//! measures. The same bounce as the Render window's and
//! `listen.start_bounce`.
//!
//! ```text
//! session bounce --stems
//! session bounce --set "Album" --stems --float --to /bounces/album
//! session bounce "Song one" "Song two" --rate 44100
//! ```

use std::{sync::Arc, time::Duration};

use architect_surface::Surface;
use render::{BounceReport, BounceRequest, BounceSongs, Holds, Sample, clock};
use serde_json::{Value, json};

use crate::agent::{connect, exit, surface, which};

const USAGE: &str = r#"session bounce [song]... [options]

  no song named          the song that's open
  --set [name]           every song of a setlist (the one being played)
  --stems                a file per bus too
  --buses Drums,Vox      these buses, by name, as the stems; two of one name:
                         with a folder (Vox/Lead) or the track's number (#98)
  --no-mix               the stems only
  --mastering            the mix through the song's mastering section (else
                         the mix only; stems never go through it)
  --float                32-bit float (else 24-bit)
  --rate <hz>            else the project's own
  --tail <seconds>       the longest it rings out (10)
  --to <folder>          else Renders beside the song
  --change <json>        edits tried on a copy, which is what's exported; the
                         song keeps none of them: a list of actions, or @file
                         [{"action":"effects.bypass_block","owner":"master",
                           "layer":"Main","block":"7","bypass":true}]
  --versions <json>      several versions of each song, 16 at most, each its
                         own file: [{"name":"Loud","change":[...]}], or @file
  --matched              each version's mix once more, all as loud as the
                         quietest, to judge them by
  --json                 the report as JSON
  --socket, --session    which app, as `session do`"#;

/// How often its report is read.
const EVERY: Duration = Duration::from_millis(500);

/// What was asked for.
#[derive(Debug, Clone, PartialEq, Default)]
struct Ask {
    request: BounceRequest,
    json: bool,
    /// Which app: passed on.
    app: Vec<String>,
}

/// `text` as what `option` takes, or what the file it names holds (`@file`).
fn read_json<T: serde::de::DeserializeOwned>(option: &str, text: &str, here: &std::path::Path) -> Result<T, String> {
    let wrong = |why: String| format!("{option}: {why}");
    let held = match text.strip_prefix('@') {
        Some(file) => std::fs::read_to_string(here.join(file)).map_err(|why| wrong(format!("{file}: {why}")))?,
        None => text.to_owned(),
    };
    serde_json::from_str(&held).map_err(|why| wrong(why.to_string()))
}

fn parse(args: &[String], here: &std::path::Path) -> Result<Ask, String> {
    let mut ask = Ask::default();
    let mut names = Vec::new();
    let mut set = None;
    let mut rest = args.iter().peekable();
    while let Some(word) = rest.next() {
        if word == "--set" {
            set = Some(rest.next_if(|next| !next.starts_with("--")).cloned());
            continue;
        }
        let mut value = || rest.next().ok_or_else(|| format!("{word} needs a value"));
        let request = &mut ask.request;
        match word.as_str() {
            "--stems" => request.stems = true,
            "--buses" => {
                request.stems = true;
                request.buses = value()?
                    .split(',')
                    .map(|name| name.trim().to_owned())
                    .filter(|name| !name.is_empty())
                    .collect();
            }
            "--no-mix" => (request.mix, request.stems) = (false, true),
            "--mastering" => request.mastering = true,
            "--float" => request.sample = Sample::Float32,
            "--rate" => request.sample_rate = Some(value()?.parse().map_err(|_| "--rate is in Hz: 48000".to_owned())?),
            "--tail" => {
                let seconds: f64 = value()?.parse().map_err(|_| "--tail is in seconds: 10".to_owned())?;
                request.tail_ms = (seconds.max(0.0) * 1000.0) as u32;
            }
            "--to" => request.folder = Some(here.join(value()?).to_string_lossy().into_owned()),
            "--change" => request.change = read_json(word, value()?, here)?,
            "--versions" => request.versions = read_json(word, value()?, here)?,
            "--matched" => request.matched = true,
            "--json" => ask.json = true,
            "--socket" | "--session" => ask.app.extend([word.clone(), value()?.clone()]),
            flag if flag.starts_with("--") => return Err(format!("{flag}?\n\n{USAGE}")),
            _ => names.push(word.clone()),
        }
    }
    ask.request.songs = match (set, names.is_empty()) {
        (Some(_), false) => return Err("a set, or songs by name: not both".to_owned()),
        (Some(Some(setlist)), true) => BounceSongs::Setlist(setlist),
        (Some(None), true) => BounceSongs::PlayingSet,
        (None, false) => BounceSongs::Named(names),
        (None, true) => BounceSongs::Open,
    };
    ask.request.check().map_err(|why| why.to_string())?;
    Ok(ask)
}

/// A row for each file, then what a song hasn't got.
fn table(report: &BounceReport) -> String {
    let mut lines = vec![format!(
        "{:<40} {:>9} {:>8} {:>8} {:>6}",
        "File", "Length", "LUFS-I", "dBTP", "Clips"
    )];
    for song in &report.songs {
        for file in &song.files {
            let what = match &file.holds {
                Holds::Mix if song.version.is_empty() => song.title.clone(),
                Holds::Mix => format!("{} ({})", song.title, song.version),
                Holds::Stem { bus } => format!("  {bus}"),
            };
            lines.push(format!(
                "{what:<40} {:>9} {:>8.1} {:>8.1} {:>6}",
                clock(file.length_s()),
                file.loudness.integrated_lufs,
                file.loudness.true_peak_dbtp,
                file.clips,
            ));
        }
        if song.mastering {
            lines.push("  with mastering".to_owned());
        }
        if let render::BouncePhase::Failed { why } = &song.phase {
            lines.push(format!("{}: not made: {why}", song.title));
        }
        if let Some(matched) = &song.matched {
            lines.push(format!("  at {:.1} LUFS: {}", matched.integrated_lufs, matched.path));
        }
        if !song.silent.is_empty() {
            lines.push(format!("  silent, no file: {}", song.silent.join(", ")));
        }
        if !song.missing.is_empty() {
            lines.push(format!("  no such bus: {}", song.missing.join(", ")));
        }
        if !song.shared.is_empty() {
            lines.push(format!("  several tracks of one name: {}", song.shared.join(", ")));
        }
    }
    lines.push(report.folder.clone());
    lines.join("\n")
}

/// Start it and follow it to its end, each new line of its progress said.
fn follow(app: &Arc<dyn Surface>, request: &BounceRequest) -> Result<BounceReport, String> {
    let read = |op: &str, given: Value| -> Result<BounceReport, String> {
        let answer = app.call(op, given).map_err(|fault| fault.to_string())?;
        serde_json::from_value(answer).map_err(|why| format!("an answer that isn't a bounce's: {why}"))
    };
    let asked = serde_json::to_value(request).map_err(|why| why.to_string())?;
    let mut report = read("listen.start_bounce", asked)?;
    let mut said = String::new();
    while report.running() {
        let line = report.status();
        if line != said {
            eprintln!("{line}");
            said = line;
        }
        std::thread::sleep(EVERY);
        report = read("listen.read_bounce", json!({ "id": report.id }))?;
    }
    Ok(report)
}

/// `session bounce …`: exit 0 when every file was made.
pub fn bounce(args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("{USAGE}");
        return 0;
    }
    let asked = std::env::current_dir()
        .map_err(|why| why.to_string())
        .and_then(|here| parse(args, &here));
    let ask = match asked {
        Ok(ask) => ask,
        Err(why) => {
            eprintln!("session bounce: {why}");
            return exit::REFUSED;
        }
    };
    let app = match connect(&which(&ask.app)) {
        Ok(client) => surface(client),
        Err(why) => {
            eprintln!("session bounce: {why}");
            return exit::NO_STUDIO;
        }
    };
    match follow(&app, &ask.request) {
        Ok(report) => {
            if ask.json {
                println!("{}", serde_json::to_value(&report).unwrap_or(Value::Null));
            } else {
                println!("{}", table(&report));
            }
            eprintln!("{}", report.status());
            if report.phase == render::BouncePhase::Finished {
                0
            } else {
                exit::REFUSED
            }
        }
        Err(why) => {
            eprintln!("session bounce: {why}");
            exit::REFUSED
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn asked(line: &[&str]) -> Result<BounceRequest, String> {
        let args: Vec<String> = line.iter().map(ToString::to_string).collect();
        parse(&args, Path::new("/here")).map(|ask| ask.request)
    }

    #[test]
    fn a_set_songs_by_name_or_the_open_song_are_asked_for() {
        assert_eq!(asked(&[]), Ok(BounceRequest::default()));
        let playing = asked(&["--set", "--stems"]).unwrap();
        assert_eq!((playing.songs, playing.stems), (BounceSongs::PlayingSet, true));
        let album = asked(&["--set", "Album", "--float", "--to", "out"]).unwrap();
        assert_eq!(album.songs, BounceSongs::Setlist("Album".into()));
        assert_eq!((album.sample, album.folder), (Sample::Float32, Some("/here/out".into())));
        let two = asked(&["One", "Two", "--buses", "Drums, Vox", "--no-mix", "--tail", "2.5"]).unwrap();
        assert_eq!(two.songs, BounceSongs::Named(vec!["One".into(), "Two".into()]));
        assert_eq!(
            (two.mix, two.buses, two.tail_ms),
            (false, vec!["Drums".to_owned(), "Vox".to_owned()], 2_500)
        );
    }

    #[test]
    fn trial_changes_are_read_as_json_or_from_a_file() {
        let edit = r#"[{"action":"mixer.set_volume","id":"master","gain":0.5}]"#;
        let one = asked(&["--change", edit]).unwrap();
        assert_eq!((one.change.len(), one.change[0].name.as_str()), (1, "mixer.set_volume"));
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("versions.json");
        std::fs::write(&file, format!(r#"[{{"name":"As it is"}},{{"name":"Quiet","change":{edit}}}]"#)).unwrap();
        let two = asked(&["--versions", &format!("@{}", file.display())]).unwrap();
        assert_eq!(two.versions.iter().map(|version| version.change.len()).collect::<Vec<_>>(), [0, 1]);
        assert!(
            asked(&["--versions", r#"[{"name":"A"},{"name":"B"}]"#, "--matched"])
                .unwrap()
                .matched
        );
        assert!(asked(&["--matched"]).is_err(), "of what?");
        assert!(asked(&["--versions", r#"[{"change":[]}]"#]).is_err(), "no name");
        assert!(asked(&["--change", "louder"]).is_err());
    }

    #[test]
    fn what_cannot_be_made_is_refused_before_anything_starts() {
        for line in [
            &["One", "--set"][..],
            &["--rate", "11025"],
            &["--rate"],
            &["--tail", "90"],
            &["--loud"],
        ] {
            assert!(asked(line).is_err(), "{line:?}");
        }
    }
}
