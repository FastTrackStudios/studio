//! `showcase`: Studio in pictures, fast (one view on a fixture, no engine).
//!
//! ```text
//! showcase shot <name> [--theme <t>] [--out <file.png>]   one shot, one theme
//! showcase stills --theme <t> --out <dir>                  every fast shot in one theme
//! showcase gallery [--out <dir>] [--check]                 every fast shot in every theme, and the page
//! showcase interactions [--out <dir>] [--theme <t>] [--only <name>]   one clip per gesture, and the page
//! ```
//! `--check` writes nothing: it says which shots look different from the
//! committed gallery (more than 0.5% of pixels moved by more than 24 of 255
//! levels of lightness), so a person looks at exactly those.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use showcase::{NotTaken, gallery, interactions, take};
use showcase_kit::{
    chrome::LOOKS,
    diff, film,
    gallery::{file_name, page},
};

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
        Some("interactions") => clips(&args[1..]),
        _ => {
            Err("usage: showcase shot <name> [--theme t] [--out f.png] | stills --theme t --out dir | gallery [--out dir] [--check]".into())
        }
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
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn shot(args: &[String]) -> Result<(), String> {
    let name = args.first().ok_or("which shot?")?;
    let gallery = gallery();
    let shot = gallery.shot(name).ok_or_else(|| {
        format!(
            "no shot named {name}: {}",
            gallery.shots.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", ")
        )
    })?;
    let theme = value(args, "--theme").unwrap_or("studio");
    let out = value(args, "--out").map_or_else(
        || {
            PathBuf::from("target/showcase/shots")
                .join(theme)
                .join(format!("{}.png", file_name(&shot.name)))
        },
        PathBuf::from,
    );
    let (picture, _) = take(shot, theme).map_err(|why| why.to_string())?;
    film::write(&out, &film::png(&picture)).map_err(|why| why.to_string())?;
    println!("{}", out.display());
    Ok(())
}

/// Each shot's name and where it went, or why not.
type Taken = Vec<(String, Result<String, String>)>;

/// Every fast shot in `theme` into `out`; what can't be taken here, said.
/// The shots that look changed (with `check`), and where each went or why not.
fn all_in(theme: &str, out: &Path, check: bool) -> Result<(Vec<String>, Taken), String> {
    let mut changed = Vec::new();
    let mut made = Vec::new();
    for shot in &gallery().shots {
        let path = out.join(theme).join(format!("{}.png", file_name(&shot.name)));
        let relative = format!("{theme}/{}.png", file_name(&shot.name));
        let taken = take(shot, theme);
        // A shot from a script is made by the app (`just showcase-shot`): the page shows it when it's there.
        let made_by_the_app = matches!(taken, Err(NotTaken::NeedsTheApp)) && path.exists();
        made.push((
            shot.name.clone(),
            if made_by_the_app {
                Ok(relative.clone())
            } else {
                taken.as_ref().map(|_| relative.clone()).map_err(ToString::to_string)
            },
        ));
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
            println!(
                "these look different from {} (more than {:.1}% of pixels moved):",
                out.display(),
                CHANGED * 100.0
            );
            for line in &changed {
                println!("  {line}");
            }
        }
        return Ok(());
    }
    let gallery = gallery();
    let text = page(&gallery, &themes, |theme, shot| {
        made.iter()
            .find(|(t, s, _)| t == theme && *s == shot.name)
            .map_or_else(|| Err("not taken".into()), |(_, _, path)| path.clone())
    });
    film::write(&out.join("README.md"), text.as_bytes()).map_err(|why| why.to_string())?;
    println!("{}", out.join("README.md").display());
    Ok(())
}

/// Every interaction's clip in every theme (or one), and each view's page.
fn clips(args: &[String]) -> Result<(), String> {
    // `--set signal`: that view's clips alone (its folder's name).
    let only = value(args, "--set");
    for set in interactions::SETS.iter().filter(|set| only.is_none_or(|only| set.folder == only)) {
        clips_of(set, args)?;
    }
    Ok(())
}

/// One view's clips, and its page.
fn clips_of(set: &interactions::Set, args: &[String]) -> Result<(), String> {
    use showcase_kit::runner::Filming;
    let top = PathBuf::from(value(args, "--out").unwrap_or("docs/showcase/interactions"));
    let out = if set.folder.is_empty() { top } else { top.join(set.folder) };
    let themes: Vec<&str> = match value(args, "--theme") {
        Some(theme) => vec![theme],
        None => LOOKS.iter().map(|look| look.name).collect(),
    };
    let only = value(args, "--only");
    let filming = Filming {
        shrink: 2,
        ..Filming::default()
    };
    let mut rows = Vec::new();
    for interaction in set.interactions().interactions {
        if only.is_some_and(|only| !interaction.name.eq_ignore_ascii_case(only)) {
            continue;
        }
        let mut state = None;
        for theme in &themes {
            let filmed = interactions::film(&interaction, set.view, theme, &filming)?;
            let path = out.join(theme).join(format!("{}.gif", file_name(&interaction.name)));
            let bytes = film::gif(&filmed.run.frames, (100 / filming.fps) as u16);
            film::write(&path, &bytes).map_err(|why| why.to_string())?;
            let done = interactions::done(&filmed);
            println!(
                "{} ({} bytes): {}",
                path.display(),
                bytes.len(),
                done.as_ref().map_or_else(|why| format!("NOT YET: {why}"), |()| "done".to_owned())
            );
            state.get_or_insert(done);
        }
        rows.push(interactions::Row {
            name: interaction.name,
            binding: interaction.binding,
            from: set.file,
            clip: state,
        });
    }
    if only.is_some() {
        return Ok(());
    }
    for (name, binding) in set.gestures {
        if !rows.iter().any(|row| row.name.eq_ignore_ascii_case(name)) {
            rows.push(interactions::Row {
                name: (*name).into(),
                binding: (*binding).into(),
                from: "the view's gestures",
                clip: None,
            });
        }
    }
    let mut page = format!(
        "# {}, gesture by gesture\n\nOne clip per gesture, made by `just interactions` from `apps/showcase/{}`: real pointer and key events through the view, the held keys in the key badge. *Not yet* is a gesture the view can't do yet (the run says why); *no clip* is one the view lists with no clip written.\n\n",
        set.title, set.file
    );
    let done = rows.iter().filter(|r| matches!(r.clip, Some(Ok(())))).count();
    page.push_str(&format!(
        "{done} of {} gestures done.\n\n| clip | gesture | binding | |\n|---|---|---|---|\n",
        rows.len()
    ));
    for row in &rows {
        let file = file_name(&row.name);
        let (clip, state) = match &row.clip {
            Some(Ok(())) => (format!("![{}]({}/{file}.gif)", row.name, themes[0]), "done".to_owned()),
            Some(Err(why)) => (
                format!("![{}]({}/{file}.gif)", row.name, themes[0]),
                format!("**not yet**: {}", why.replace('|', "\\|")),
            ),
            None => (String::new(), format!("no clip ({})", row.from)),
        };
        let others: Vec<String> = themes[1..]
            .iter()
            .filter(|_| row.clip.is_some())
            .map(|t| format!("[{t}]({t}/{file}.gif)"))
            .collect();
        page.push_str(&format!(
            "| {clip} | {} {} | {} | {state} |\n",
            row.name,
            others.join(" "),
            row.binding
        ));
    }
    if set.view == view_shell::View::Arrangement {
        let map = interactions::mouse_map();
        page.push_str(&format!("\n## The mouse map's arrangement bindings ({})\n\nFrom the factory mouse map (`factory-settings`, `keymaps/studio/mouse-profile.styx`): each is a gesture the arrangement is meant to have. A clip above covers some; the rest are gaps.\n\n<details><summary>All {} bindings</summary>\n\n| context | modifiers | does |\n|---|---|---|\n", map.len(), map.len()));
        for (ctx, mods, desc) in map {
            page.push_str(&format!(
                "| {ctx} | `{}` | {desc} |\n",
                if mods.is_empty() { "none" } else { &mods }
            ));
        }
        page.push_str("\n</details>\n");
    }
    film::write(&out.join("README.md"), page.as_bytes()).map_err(|why| why.to_string())?;
    println!("{}", out.join("README.md").display());
    Ok(())
}
