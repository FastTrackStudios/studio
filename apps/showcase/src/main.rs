//! `showcase`: Studio in pictures, fast (one view on a fixture, no engine).
//!
//! ```text
//! showcase shot <name> [--theme <t>] [--out <file.png>]   one shot, one theme
//! showcase stills --theme <t> --out <dir>                  every fast shot in one theme
//! showcase gallery [--out <dir>] [--check]                 every fast shot in every theme, and the page
//! ```
//! `--check` writes nothing: it says which shots look different from the
//! committed gallery (more than 0.5% of pixels moved by more than 24 of 255
//! levels of lightness), so a person looks at exactly those.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use showcase::{NotTaken, gallery, take};
use showcase_kit::{chrome::LOOKS, diff, film, gallery::{file_name, page}};

/// The share of pixels that may move before a shot counts as changed.
const CHANGED: f64 = 0.005;

fn main() -> ExitCode {
    // First, so everything after it is traced.
    let _telemetry = match telemetry::setup::init(env!("CARGO_PKG_NAME")) {
        Ok(telemetry) => telemetry,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.first().map(String::as_str) {
        Some("shot") => shot(&args[1..]),
        Some("stills") => stills(&args[1..]),
        Some("gallery") => whole(&args[1..]),
        _ => Err("usage: showcase shot <name> [--theme t] [--out f.png] | stills --theme t --out dir | gallery [--out dir] [--check]".into()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("showcase: {why}");
            ExitCode::FAILURE
        }
    }
}

fn value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

fn shot(args: &[String]) -> Result<(), String> {
    let name = args.first().ok_or("which shot?")?;
    let gallery = gallery();
    let shot = gallery.shot(name).ok_or_else(|| format!("no shot named {name}: {}", gallery.shots.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", ")))?;
    let theme = value(args, "--theme").unwrap_or("studio");
    let out = value(args, "--out").map_or_else(|| PathBuf::from("target/showcase/shots").join(theme).join(format!("{}.png", file_name(&shot.name))), PathBuf::from);
    let (picture, _) = take(shot, theme).map_err(|why| why.to_string())?;
    film::write(&out, &film::png(&picture)).map_err(|why| why.to_string())?;
    println!("{}", out.display());
    Ok(())
}

/// Every fast shot in `theme` into `out`; what can't be taken here, said.
/// The shots that look changed (with `check`), and where each went or why not.
fn all_in(theme: &str, out: &Path, check: bool) -> Result<(Vec<String>, Vec<(String, Result<String, String>)>), String> {
    let mut changed = Vec::new();
    let mut made = Vec::new();
    for shot in &gallery().shots {
        let path = out.join(theme).join(format!("{}.png", file_name(&shot.name)));
        let relative = format!("{theme}/{}.png", file_name(&shot.name));
        let taken = take(shot, theme);
        made.push((shot.name.clone(), taken.as_ref().map(|_| relative.clone()).map_err(ToString::to_string)));
        match taken {
            Ok((picture, _)) if check => {
                let old = std::fs::read(&path).ok().and_then(|bytes| film::read_png(&bytes));
                let moved = old.as_ref().map_or(1.0, |old| diff::changed_share(old, &picture));
                if moved > CHANGED {
                    changed.push(format!("{theme}/{} ({:.1}% moved)", shot.name, moved * 100.0));
                }
            }
            Ok((picture, _)) => {
                film::write(&path, &film::png(&picture)).map_err(|why| why.to_string())?;
                println!("{}", path.display());
            }
            Err(NotTaken::NeedsTheApp) => println!("{theme}/{}: {}", shot.name, NotTaken::NeedsTheApp),
            Err(why) => println!("{theme}/{}: {why}", shot.name),
        }
    }
    Ok((changed, made))
}

fn stills(args: &[String]) -> Result<(), String> {
    let theme = value(args, "--theme").ok_or("which theme? (--theme studio|ableton|pro-tools)")?;
    let out = PathBuf::from(value(args, "--out").ok_or("where? (--out <dir>)")?);
    all_in(theme, &out, false).map(drop)
}

fn whole(args: &[String]) -> Result<(), String> {
    let out = PathBuf::from(value(args, "--out").unwrap_or("docs/showcase/gallery"));
    let check = args.iter().any(|a| a == "--check");
    let themes: Vec<&str> = LOOKS.iter().map(|look| look.name).collect();
    let mut changed = Vec::new();
    let mut made = Vec::new();
    for theme in &themes {
        let (looks_changed, taken) = all_in(theme, &out, check)?;
        changed.extend(looks_changed);
        made.extend(taken.into_iter().map(|(shot, path)| ((*theme).to_owned(), shot, path)));
    }
    if check {
        if changed.is_empty() {
            println!("no shot looks different from {}", out.display());
        } else {
            println!("these look different from {} (more than {:.1}% of pixels moved):", out.display(), CHANGED * 100.0);
            for line in &changed {
                println!("  {line}");
            }
        }
        return Ok(());
    }
    let gallery = gallery();
    let text = page(&gallery, &themes, |theme, shot| {
        made.iter().find(|(t, s, _)| t == theme && *s == shot.name).map_or_else(|| Err("not taken".into()), |(_, _, path)| path.clone())
    });
    film::write(&out.join("README.md"), text.as_bytes()).map_err(|why| why.to_string())?;
    println!("{}", out.join("README.md").display());
    Ok(())
}
