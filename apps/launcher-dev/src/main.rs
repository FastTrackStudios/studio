//! The Launcher's pages alone, without the engine: for `dx serve` (hot
//! reload) while the pages are worked on. The library and the setlists are
//! read from their folders (`LAUNCHER_SONGS`, `LAUNCHER_SETLISTS`; else
//! `~/Drive/Studio/Songs` and `Setlists`); `LAUNCHER_PLACE` (home, sessions,
//! setlists, signal) opens it there; `LAUNCHER_NOW_PLAYING` shows the
//! now-playing bar. What a press would do in Studio (open
//! a session, make a project) is printed instead.
//!
//! ```sh
//! dx serve -p launcher-dev --platform linux --renderer native
//! # No window: drawn on the CPU, pressed by selector, saved as a PNG.
//! launcher-dev shot out.png [--size 1440x900] [--click 'SELECTOR']...
//! ```
//!
//! Ignition's pages alone: `cargo run -p ignition-pages --example draw`.

use std::path::{Path, PathBuf};

use dioxus::prelude::*;
use launcher_model::navigation::{Opened, Place, Where};
use launcher_model::{Does, Launcher, RunningOrder, SessionFacts, SongSheet};
use setlist::SetlistStore as _;
use setlist_files::{FolderStore, Folders};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("dump") {
        // What the Launcher would list, as text: for a quick look at the data.
        let listed = listed(&store());
        for card in &listed.sessions {
            println!(
                "{} :: {:?} | {:?} | tags {:?} | sets {:?} | {:?} {:?} {:?} | saved {} | art {}",
                card.path,
                card.title,
                card.artist,
                card.tags,
                card.sets,
                card.stage,
                card.key,
                card.length,
                card.saved,
                card.art.is_some()
            );
        }
        let store = store();
        let library = store.library();
        let ids: Vec<String> = library.songs().map(|placed| format!("{:?}", placed.song.id)).take(3).collect();
        println!("library ids e.g. {ids:?}");
        for set in store.setlists().setlists() {
            let first = set.entries.first().map(|e| format!("{:?}", e.piece));
            println!(
                "set {:?} kind {:?}: {} entries, first {first:?}",
                set.name,
                set.details.kind,
                set.entries.len()
            );
        }
        for record in &listed.records {
            println!("record {:?} {} tracks {:?}", record.name, record.tracks, record.stages);
        }
        let loaded = store.load();
        for event in loaded.setlists.events() {
            println!(
                "event {:?} {:?} recurs {:?} of {:?}",
                event.id.0, event.name, event.recurs, event.of
            );
        }
        for problem in &loaded.problems {
            println!("problem {problem:?}");
        }
        for set in loaded.setlists.setlists() {
            if let Ok(resolved) = store.resolve_in(&loaded, &set.id) {
                let here = resolved
                    .availability
                    .iter()
                    .filter(|a| matches!(a, setlist::Availability::Here { .. }))
                    .count();
                println!("set {:?}: {here} of {} entries here", set.name, set.entries.len());
            }
        }
        return;
    }
    if args.first().map(String::as_str) == Some("shot") {
        std::process::exit(shot(&args[1..]));
    }
    let attributes = dioxus_native::WindowAttributes::default()
        .with_title("Launcher — dev")
        .with_surface_size(dioxus_native::LogicalSize::new(1440.0, 900.0));
    dioxus_native::launch_cfg_with_props(
        App,
        AppProps {
            windowed: true,
            width: 1440.0,
        },
        vec![],
        vec![Box::new(attributes)],
    );
}

fn folder(var: &str, under: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        home.join("Drive/Studio").join(under)
    })
}

fn store() -> FolderStore {
    FolderStore::new(Folders {
        songs: folder("LAUNCHER_SONGS", "Songs"),
        setlists: folder("LAUNCHER_SETLISTS", "Setlists"),
    })
}

/// What the Launcher lists, as Studio reads it (`studio::launcher::home`), less the engine's.
fn listed(store: &FolderStore) -> Launcher {
    let folders = store.folders().clone();
    let all = store.setlists();
    let library = store.library();
    let mut setlists = launcher_model::setlist_cards(&all);
    // A setlist's own art: `<its name>.png` (or .jpg…) in the setlists' folder.
    for card in &mut setlists {
        card.art = art_in(&folders.setlists, Some(&card.name));
    }
    let root = folders.songs.display().to_string();
    // When a session was last saved: its `<folder>/<name>.session`'s time.
    let saved = |path: &str| {
        // As Studio finds it (`studio::launcher::session_file`): the folder's `.session`.
        let file = std::fs::read_dir(path).ok().and_then(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .find(|p| p.is_file() && p.extension().is_some_and(|ext| ext == "session"))
        });
        file.and_then(|file| std::fs::metadata(file).ok())
            .and_then(|meta| meta.modified().ok())
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |since| since.as_millis() as i64)
    };
    let song_art = |folder: &str| art_in(&Path::new(folder).join("Media"), None).or_else(|| art_in(Path::new(folder), None));
    let sessions = launcher_model::library_sessions(&library, &all, &root, saved, song_art);
    let records = launcher_model::record_cards(&setlists, &all, &library, |name| art_in(&folders.setlists, Some(name)));
    let shows = launcher_model::show_cards(&all, &setlists, |name| art_in(&folders.setlists, Some(name)));
    Launcher {
        setlists,
        shows,
        sessions,
        records,
        songs_folder: root,
        setlists_folder: folders.setlists.display().to_string(),
        today: Some(launcher_model::date_of(today())),
        ..Launcher::default()
    }
    // Who I am: `LAUNCHER_PERSON` (a person's key or name), else Studio's config's `person`.
    .as_person(&all, person().as_deref())
}

/// `LAUNCHER_PERSON`, else the `person` line of `~/.config/studio/studio.styx`.
fn person() -> Option<String> {
    std::env::var("LAUNCHER_PERSON").ok().or_else(|| {
        let home = std::env::var_os("HOME").map(PathBuf::from)?;
        let text = std::fs::read_to_string(home.join(".config/studio/studio.styx")).ok()?;
        text.lines()
            .find_map(|line| line.trim().strip_prefix("person "))
            .map(|value| value.trim().trim_matches('"').to_owned())
    })
}

/// Today, in days since 1970, in this computer's time zone.
fn today() -> i64 {
    let now = jiff::Zoned::now();
    (now.timestamp().as_second() + i64::from(now.offset().seconds())).div_euclid(86_400)
}

fn first_place() -> Place {
    match std::env::var("LAUNCHER_PLACE").unwrap_or_default().as_str() {
        "sessions" => Place::Sessions,
        "setlists" => Place::Setlists,
        "shows" | "lights" => Place::LightShows,
        "rig" | "signal" => Place::Rig,
        _ => Place::Home,
    }
}

/// Draws the Launcher with no screen, presses each `--click` selector in
/// turn, and writes the picture to the first argument.
fn shot(args: &[String]) -> i32 {
    let Some(out) = args.first() else {
        eprintln!("launcher-dev shot OUT.png [--size WxH] [--click SELECTOR]...");
        return 2;
    };
    let size = args
        .windows(2)
        .find(|pair| pair[0] == "--size")
        .and_then(|pair| pair[1].split_once('x'))
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .unwrap_or((1440, 900));
    let vdom = VirtualDom::new_with_props(
        App,
        AppProps {
            windowed: false,
            width: f64::from(size.0),
        },
    );
    let mut window = headless_window::Headless::new(vdom, size, 0.0);
    let mut now = 0.0;
    window.settle(now);
    for pair in args.windows(2).filter(|pair| pair[0] == "--click") {
        let Some(at) = window.middle(&pair[1]) else {
            eprintln!("launcher-dev shot: nothing matches {}", pair[1]);
            return 1;
        };
        now += 50.0;
        window.move_to(at, false, now);
        eprintln!("launcher-dev shot: {} at {at:?}, cursor {}", pair[1], window.cursor());
        now += 50.0;
        window.down(at, now);
        now += 50.0;
        window.up(at, now);
        now += 400.0;
        window.settle(now);
    }
    // Let transitions and animations finish before the picture.
    window.settle(now + 1000.0);
    for (text, glyph) in window.missing_glyphs() {
        eprintln!("launcher-dev shot: no glyph for {glyph:?} in {text:?}");
    }
    match headless_window::write_png(Path::new(out), &window.pixels()) {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("launcher-dev shot: {out}: {why}");
            1
        }
    }
}

/// `windowed`: in a native window (its size followed), not drawn headless;
/// `width` the first, logical px.
#[component]
fn App(windowed: bool, width: f64) -> Element {
    let store = use_hook(|| std::rc::Rc::new(store()));
    let listed_now = {
        let store = store.clone();
        move || listed(&store)
    };
    let mut home = use_signal(listed_now.clone());
    let mut at = use_signal(|| Where {
        place: first_place(),
        ..Where::default()
    });
    let mut order = use_signal(|| None::<RunningOrder>);
    let session = use_signal(|| None::<SessionFacts>);
    let song = use_signal(|| None::<SongSheet>);
    // The window's width in logical px: its surface over its scale.
    let surface = use_signal(|| width);
    let scale = use_signal(|| 1.0);
    let on_does = move |does: Does| match does {
        Does::Go(next) => {
            let setlist = next.stack.iter().rev().find_map(|opened| match opened {
                Opened::Setlist(id) | Opened::Notes(id) => Some(id.clone()),
                Opened::Session(_) | Opened::Show(_) | Opened::Realtime => None,
            });
            match setlist {
                Some(id) if order.peek().as_ref().map(|order| &order.id) != Some(&id) => {
                    let resolved = store.resolve(id).ok();
                    order.set(resolved.map(|resolved| {
                        let mut order = launcher_model::running_order(&resolved, &store.library());
                        order.teams = launcher_model::teams(&resolved.setlist, &store.setlists());
                        // Each song's art, as Studio finds it.
                        for row in &mut order.rows {
                            if let launcher_model::RowKind::Song { folder: Some(folder), .. } = &row.what {
                                let folder = Path::new(folder);
                                row.art = art_in(&folder.join("Media"), None).or_else(|| art_in(folder, None));
                            }
                        }
                        order
                    }));
                }
                Some(_) => {}
                None => order.set(None),
            }
            if next.top().is_none() {
                home.set(listed_now());
            }
            at.set(next);
        }
        does => eprintln!("launcher-dev: Studio would do {does:?}"),
    };
    let width = use_memo(move || surface() / scale());
    // `LAUNCHER_NOW_PLAYING="Title|Section · Set|seconds|length"`: the
    // now-playing bar as the phone shows it while a song is loaded.
    let now = std::env::var("LAUNCHER_NOW_PLAYING").ok().map(|given| {
        let mut parts = given.split('|');
        let mut text = || parts.next().unwrap_or_default().to_owned();
        let (title, line, seconds, length) = (text(), text(), text(), text());
        launcher_view::NowPlaying {
            title,
            line,
            playing: true,
            seconds: seconds.parse().unwrap_or(0.0),
            length: length.parse().ok(),
        }
    });
    let on_now = EventHandler::new(|press: launcher_view::NowPress| eprintln!("launcher-dev: now playing {press:?}"));
    rsx! {
        launcher_view::LauncherPage { home, at, order, session, song, width, on_does, now, on_now,
            page: rsx! {},
        }
        // A shot is one frame: a page's way in would be caught at its start.
        if windowed {
            Followed { surface, scale }
        } else {
            style { ".page {{ animation: none !important; }}" }
        }
    }
}

/// The native window's size and scale, as it's resized.
#[component]
fn Followed(mut surface: Signal<f64>, mut scale: Signal<f64>) -> Element {
    dioxus_native::use_window_event(move |event, _| match event {
        dioxus_native::winit::event::WindowEvent::SurfaceResized(size) => surface.set(f64::from(size.width)),
        dioxus_native::winit::event::WindowEvent::ScaleFactorChanged { scale_factor, .. } => scale.set(*scale_factor),
        _ => {}
    });
    VNode::empty()
}

/// The image files art is read from, by extension, and their types.
const ART: [(&str, &str); 4] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("webp", "image/webp"),
];

/// The art in `folder` as a `data:` URL, as Studio finds it (`studio::launcher::art_in`).
fn art_in(folder: &Path, named: Option<&str>) -> Option<String> {
    let typed = |path: &Path| {
        let ext = path.extension()?.to_str()?.to_lowercase();
        ART.iter().find(|(each, _)| *each == ext).map(|(_, kind)| *kind)
    };
    let found = match named {
        Some(name) => ART
            .iter()
            .map(|(ext, _)| folder.join(format!("{name}.{ext}")))
            .find(|path| path.is_file()),
        None => {
            let images: Vec<PathBuf> = std::fs::read_dir(folder)
                .ok()?
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_file() && typed(path).is_some())
                .collect();
            let named = |path: &&PathBuf| {
                path.file_stem()
                    .and_then(|stem| stem.to_str())
                    .is_some_and(|stem| ["cover", "art", "folder", "album"].contains(&stem.to_lowercase().as_str()))
            };
            images
                .iter()
                .find(named)
                .cloned()
                .or_else(|| (images.len() == 1).then(|| images[0].clone()))
        }
    }?;
    let kind = typed(&found)?;
    if std::fs::metadata(&found).ok()?.len() > 4 * 1024 * 1024 {
        return None;
    }
    use base64::Engine as _;
    Some(format!(
        "data:{kind};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(std::fs::read(&found).ok()?)
    ))
}
