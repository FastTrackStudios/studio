//! `studio-showcase`: scripted people in Studio's windows, filmed.
//!
//! ```text
//! studio-showcase run <script.styx> [--out <dir>] [--fps 10] [--shrink 2] [--above] [--steps] [--apng] [--stills] [--png-at 3.5,7]
//! studio-showcase shot <name> [--theme <t>] [--out <file.png>]      a gallery shot taken from a script
//! studio-showcase loading <session folder> [--out <dir>] [--offline]  a big session opened as the app opens one: the splash, then the window
//! ```
//!
//! Everything goes under `target/showcase/` unless told. The fast path
//! (one view on a fixture, no engine) is `apps/showcase`'s `showcase-shot`.

use std::path::{Path, PathBuf};
use std::time::Instant;

use showcase_kit::{
    film::{self, Arrange},
    gallery::{self, Gallery},
    runner::{self, Filming, Outcome, Still},
    script::Script,
};
use studio::showcase::{ShowRoom, engine};

fn main() {
    let _telemetry = telemetry::setup::init("studio-showcase");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("run") => run(&args[1..]),
        Some("shot") => shot(&args[1..]),
        Some("loading") => loading(&args[1..]),
        _ => Err("usage: showcase run <script.styx> [--out <dir>] [--fps N] [--shrink N] [--above] [--steps] [--apng] [--stills]\n       showcase shot <name> [--theme <t>] [--out <file.png>]".into()),
    };
    if let Err(why) = result {
        eprintln!("showcase: {why}");
        std::process::exit(1);
    }
}

fn flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

/// The folder scripts and the gallery live in.
fn home() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../showcase")
}

/// A script by path, or by name under `apps/showcase/scripts/`.
fn script_at(name: &str) -> Result<(PathBuf, Script), String> {
    let path = if Path::new(name).exists() {
        PathBuf::from(name)
    } else {
        home().join("scripts").join(format!("{name}.styx"))
    };
    let text = std::fs::read_to_string(&path).map_err(|why| format!("{}: {why}", path.display()))?;
    Ok((path, Script::parse(&text).map_err(|why| why.to_string())?))
}

/// The project a script opens, by fixture name.
fn opening(script: &Script) -> Result<project::ProjectState, String> {
    let name = script.opens.as_deref().unwrap_or("empty");
    view_fixtures::named(name)
        .map(|fixture| fixture.project)
        .ok_or_else(|| format!("no fixture named {name} (the fixtures: {})", view_fixtures::NAMES.join(", ")))
}

fn run(args: &[String]) -> Result<(), String> {
    let name = args.first().ok_or("which script?")?;
    let (_, script) = script_at(name)?;
    let out = PathBuf::from(value(args, "--out").unwrap_or("target/showcase"));
    let filming = Filming {
        fps: value(args, "--fps").and_then(|v| v.parse().ok()).unwrap_or(10),
        shrink: value(args, "--shrink").and_then(|v| v.parse().ok()).unwrap_or(2),
        arrange: if flag(args, "--above") {
            Arrange::OneAbove
        } else {
            Arrange::SideBySide
        },
        frames: true,
        stills: if flag(args, "--stills") { stills_for(&script) } else { Vec::new() },
    };
    let started = Instant::now();
    let mut room = ShowRoom::open(engine(&opening(&script)?)?, &script.clients)?;
    let made = runner::run(&script, &mut room, &filming).map_err(|why| why.to_string())?;
    let rendered = started.elapsed();
    let stem = out.join(&script.name);
    let delay_cs = (100 / filming.fps.max(1)) as u16;
    let gif = film::gif(&made.frames, delay_cs);
    film::write(&stem.with_extension("gif"), &gif).map_err(|why| why.to_string())?;
    println!(
        "{}: {} frames, {} bytes ({:.1} MB), rendered in {:.1} s",
        stem.with_extension("gif").display(),
        made.frames.len(),
        gif.len(),
        gif.len() as f64 / 1e6,
        rendered.as_secs_f64()
    );
    // The last frame as a still: what the clip ends on.
    if let Some(last) = made.frames.last() {
        film::write(&out.join(format!("{}-last.png", script.name)), &film::png(last)).map_err(|why| why.to_string())?;
    }
    // `--png-at 3.5,7` writes the clip's frame at each of those seconds, to look at.
    if let Some(at) = value(args, "--png-at") {
        for seconds in at.split(',').filter_map(|s| s.trim().parse::<f64>().ok()) {
            let k = ((seconds * f64::from(filming.fps)).round() as usize).min(made.frames.len().saturating_sub(1));
            if let Some(frame) = made.frames.get(k) {
                film::write(&out.join(format!("{}-at-{seconds}.png", script.name)), &film::png(frame)).map_err(|why| why.to_string())?;
            }
        }
    }
    if flag(args, "--apng") {
        let apng = film::apng(&made.frames, (1000 / filming.fps.max(1)) as u16);
        film::write(&stem.with_extension("png"), &apng).map_err(|why| why.to_string())?;
        println!("{}: {} bytes", stem.with_extension("png").display(), apng.len());
    }
    if flag(args, "--steps") {
        for (group, frames) in runner::by_group(&made) {
            let path = out.join(format!("{}-{}.gif", script.name, gallery::file_name(&group)));
            let bytes = film::gif(&frames, delay_cs);
            film::write(&path, &bytes).map_err(|why| why.to_string())?;
            println!("{}: {} frames, {} bytes", path.display(), frames.len(), bytes.len());
        }
    }
    for (name, still) in &made.stills {
        match still {
            Ok(picture) => {
                let path = out.join("stills").join(format!("{}.png", gallery::file_name(name)));
                film::write(&path, &film::png(picture)).map_err(|why| why.to_string())?;
                println!("{}", path.display());
            }
            Err(why) => println!("still {name}: {why}"),
        }
    }
    let table = runner::table(&made, &script);
    film::write(&stem.with_extension("md"), table.as_bytes()).map_err(|why| why.to_string())?;
    let failed = made.failed().len();
    println!(
        "{} steps: {} through the UI, {} via action, {failed} failed (the table: {})",
        made.reports.len(),
        made.reports
            .iter()
            .filter(|r| matches!(r.outcome, Outcome::Done(_) | Outcome::Refused(_)))
            .count(),
        made.via_action(),
        stem.with_extension("md").display()
    );
    Ok(())
}

/// `loading <session folder>`: the session opened as the app opens one,
/// filmed (`studio::loading_film`): a clip, the splash mid-load and the
/// window's first frame as stills, when each happened and the bar on the way.
fn loading(args: &[String]) -> Result<(), String> {
    let folder = PathBuf::from(args.first().ok_or("which session folder?")?);
    let out = PathBuf::from(value(args, "--out").unwrap_or("target/showcase"));
    let output = if flag(args, "--offline") {
        studio_engine::Output::Offline
    } else {
        studio_engine::Output::Null
    };
    let made = studio::loading_film::film(&folder, output)?;
    let write = |name: &str, bytes: &[u8]| -> Result<PathBuf, String> {
        let path = out.join(name);
        film::write(&path, bytes).map_err(|why| why.to_string())?;
        Ok(path)
    };
    let clip = write("loading.gif", &film::gif(&made.frames, 10))?;
    println!("{}: {} frames", clip.display(), made.frames.len());
    if let Some(still) = &made.mid_load {
        println!("{}", write("loading-mid-load.png", &film::png(still))?.display());
    }
    if let Some(still) = &made.window {
        println!("{}", write("loading-window.png", &film::png(still))?.display());
    }
    println!("{}", made.line());
    for (ms, fraction, stage) in &made.timeline {
        println!("  {ms:>6.0} ms  {:>3.0}%  {}", fraction * 100.0, stage.label());
    }
    if let Some(progress) = &made.progress {
        println!("{}", serde_json::to_string_pretty(progress).map_err(|why| why.to_string())?);
    }
    Ok(())
}

/// The gallery's shots taken from `script`, for every client whose theme they're in.
fn stills_for(script: &Script) -> Vec<Still> {
    let Ok(text) = std::fs::read_to_string(home().join("gallery.styx")) else {
        return Vec::new();
    };
    let Ok(gallery) = Gallery::parse(&text) else { return Vec::new() };
    let mut stills = Vec::new();
    for shot in gallery.shots.iter().filter(|s| s.script.as_deref() == Some(script.name.as_str())) {
        for (n, client) in script.clients.iter().enumerate() {
            if shot.who.as_deref().is_some_and(|who| !who.eq_ignore_ascii_case(&client.name)) {
                continue;
            }
            stills.push(Still {
                name: format!("{}/{}", client.theme, shot.name),
                client: n,
                seconds: shot.at.unwrap_or(script.seconds),
                element: shot.element.clone(),
            });
        }
    }
    stills
}

/// One gallery shot taken from its script, at its moment, for one theme.
fn shot(args: &[String]) -> Result<(), String> {
    let name = args.first().ok_or("which shot?")?;
    let text = std::fs::read_to_string(home().join("gallery.styx")).map_err(|why| why.to_string())?;
    let gallery = Gallery::parse(&text)?;
    let shot = gallery.shot(name).ok_or_else(|| format!("no shot named {name}"))?.clone();
    let script_name = shot
        .script
        .clone()
        .ok_or_else(|| format!("{name} is taken from a fixture: `showcase-shot {name}` (apps/showcase) is the fast way"))?;
    let (_, mut script) = script_at(&script_name)?;
    let theme = value(args, "--theme").unwrap_or("studio");
    let who = script
        .clients
        .iter()
        .position(|c| shot.who.as_deref().map_or(c.theme == theme, |who| c.name.eq_ignore_ascii_case(who)))
        .unwrap_or(0);
    script.clients[who].theme = theme.to_owned();
    script.seconds = shot.at.unwrap_or(script.seconds) + 0.1;
    let filming = Filming {
        frames: false,
        stills: vec![Still {
            name: shot.name.clone(),
            client: who,
            seconds: shot.at.unwrap_or(0.0),
            element: shot.element.clone(),
        }],
        ..Filming::default()
    };
    let mut room = ShowRoom::open(engine(&opening(&script)?)?, &script.clients)?;
    let made = runner::run(&script, &mut room, &filming).map_err(|why| why.to_string())?;
    let out = value(args, "--out").map_or_else(
        || {
            PathBuf::from("target/showcase/shots")
                .join(theme)
                .join(format!("{}.png", gallery::file_name(&shot.name)))
        },
        PathBuf::from,
    );
    let (_, picture) = made.stills.into_iter().next().ok_or("no still was taken")?;
    let picture = picture.map_err(|why| why.to_string())?;
    film::write(&out, &film::png(&picture)).map_err(|why| why.to_string())?;
    println!("{}", out.display());
    Ok(())
}
