//! Deliver the native float mixes from the latest bounce or a saved bounce.
use std::path::{Path, PathBuf};

use dioxus::prelude::*;
use studio_engine::delivery::{Tags, deliver};
use window_parts::{Button, Choices, Dialog, Field, Item, Tone};

/// Start at the chosen folder, or its nearest existing parent for a new destination.
pub(crate) fn browse_from(path: &Path, home: Option<PathBuf>) -> PathBuf {
    path.ancestors()
        .find(|dir| dir.is_dir())
        .map(Path::to_owned)
        .or(home)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// The export's folder and album name, for the album on the page: its name,
/// and a folder of its own under `beside`. What somebody typed stays; what
/// was `filled` in here before, for another album, doesn't.
fn fill_in(fields: &mut [String; 8], filled: &mut [String; 2], beside: &Path, album: &str) {
    let folder = beside.join("Masters").join(render::safe_name(album)).display().to_string();
    for ((at, says), before) in [(1, folder), (4, album.to_owned())].into_iter().zip(filled) {
        if fields[at].trim().is_empty() || fields[at] == *before {
            fields[at].clone_from(&says);
            *before = says;
        }
    }
}

#[test]
fn an_album_is_exported_under_its_name_until_somebody_types_another() {
    let mut fields: [String; 8] = Default::default();
    let mut filled: [String; 2] = Default::default();
    let mut open = |fields: &mut [String; 8], album| fill_in(fields, &mut filled, Path::new("/songs"), album);
    open(&mut fields, "First");
    assert_eq!((fields[1].as_str(), fields[4].as_str()), ("/songs/Masters/First", "First"));
    open(&mut fields, "Second");
    assert_eq!((fields[1].as_str(), fields[4].as_str()), ("/songs/Masters/Second", "Second"));
    fields[1] = "/mine".into();
    open(&mut fields, "Third");
    assert_eq!((fields[1].as_str(), fields[4].as_str()), ("/mine", "Third"));
}

#[component]
pub fn Masters(
    bounce: Option<render::BounceReport>,
    #[props(default)] album_page: bool,
    /// The album's name, as its page shows it: what it's exported as.
    #[props(default)]
    album: String,
    planned_limit: Option<f64>,
    #[props(default)] album_ready: bool,
) -> Element {
    let screen: crate::screen::Screen = use_context();
    let mut sequence = use_signal(|| album_page);
    let for_open = screen.clone();
    let mut album_limit = use_signal(|| None::<f64>);
    let mut custom = use_signal(|| false);
    let mut open = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut fields = use_signal(|| ["", "", "", "", "", "1", "", "-1"].map(String::from));
    let mut filled = use_signal(<[String; 2]>::default);
    let mut status = use_signal(String::new);
    // Whether another folder is what's needed: this one's drive isn't connected.
    let mut elsewhere = use_signal(|| false);
    let mut picking = screen.picking;
    let destination = use_callback(move |folder: PathBuf| {
        fields.write()[1] = folder.display().to_string();
        if elsewhere.replace(false) {
            status.set(String::new());
        }
    });
    let browse = move |()| {
        let at = browse_from(Path::new(&fields.peek()[1]), std::env::home_dir());
        picking.set(Some(crate::folder_pick::Pick {
            what: crate::folder_pick::For::Masters(destination),
            at,
        }));
    };
    let mut choose = move |path: String, title: String, track: usize| {
        let mut f = fields.write();
        if let Some(parent) = std::path::Path::new(&path).parent() {
            f[1] = parent.join("Masters").display().to_string();
        }
        f[0] = path;
        f[2] = title;
        f[5] = track.to_string();
        f[6].clear();
    };
    let files = bounce
        .into_iter()
        .flat_map(|b| b.songs)
        .enumerate()
        .filter_map(|(i, s)| Some((s.files.into_iter().find(|f| f.holds == render::Holds::Mix)?.path, s.title, i + 1)))
        .collect::<Vec<_>>();
    let start = use_callback(move |(): ()| {
        if busy() {
            return;
        }
        let [path, folder, title, artist, album, number, isrc, limit] = fields();
        if folder.trim().is_empty() {
            status.set("Choose an output folder".into());
            return;
        }
        if sequence() && album.trim().is_empty() {
            status.set("Type the album's name".into());
            return;
        }
        let Ok(track) = (if sequence() { Ok(0) } else { number.trim().parse() }) else {
            status.set("Track number: 1 or higher".into());
            return;
        };
        let Ok(ceiling) = limit.trim().parse() else {
            status.set("Ceiling: a number of dB, −20 to 0".into());
            return;
        };
        let ceiling = if sequence() && !custom() {
            album_limit().unwrap_or(ceiling)
        } else {
            ceiling
        };
        let prepared = if sequence() {
            if album_page && !album_ready {
                status.set("Prepare this album first".into());
                return;
            }
            let Some(ready) = screen.platform.hub.as_ref().and_then(|h| h.borrow().engine().prepared_album()) else {
                status.set("Prepare the album first".into());
                return;
            };
            Some(ready)
        } else {
            None
        };
        busy.set(true);
        elsewhere.set(false);
        status.set("Writing masters…".into());
        let goes_in = folder.clone();
        let (sent, progress) = std::sync::mpsc::channel();
        let job = std::thread::spawn(move || {
            if let Some(source) = prepared {
                return studio_engine::delivery::export_album_progress(&source, folder.as_ref(), &album, &artist, ceiling, |n, total| {
                    let _ = sent.send((n, total));
                });
            }
            deliver(
                path.as_ref(),
                folder.as_ref(),
                &Tags {
                    track,
                    title,
                    artist,
                    album,
                    isrc,
                },
                ceiling,
            )
        });
        spawn(async move {
            let since = std::time::Instant::now();
            let mut count = String::new();
            while !job.is_finished() {
                if let Some((n, total)) = progress.try_iter().last() {
                    count = format!(" {n}/{total}");
                }
                status.set(format!("Writing masters{count} · {} s", since.elapsed().as_secs()));
                futures_timer::Delay::new(std::time::Duration::from_millis(100)).await;
            }
            busy.set(false);
            let made = job.join();
            elsewhere.set(matches!(made, Ok(Err(_))) && launcher_home::drive::away_for_files(goes_in.as_ref()).is_some());
            status.set(match made {
                Ok(Ok(files)) => files
                    .iter()
                    .map(|f| {
                        format!(
                            "{} · {} bit · {:.2} s · {:.1} LUFS · {:.2} dBTP · {} clips",
                            f.tags.title, f.bits, f.seconds, f.loudness.integrated_lufs, f.loudness.true_peak_dbtp, f.clips
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
                Ok(Err(e)) => e,
                Err(_) => "Export failed".into(),
            });
        });
    });
    let modes = ["Float bounce", "Prepared album + cue + tracks"].map(String::from).to_vec();
    rsx! {
        Button {
            onpress: move |()| {
                if !busy() {
                    sequence.set(album_page);
                    let prepared = screen_ceiling(&for_open).filter(|_| !album_page || album_ready);
                    album_limit.set(prepared.or(planned_limit));
                    if !album.is_empty() {
                        fill_in(&mut fields.write(), &mut filled.write(), &for_open.folder_to_start_in(), &album);
                    }
                }
                open.set(true);
            },
            "Export masters…"
        }
        if open() {
            Dialog { title: "Export masters", width: 640, onclose: move |()| open.set(false),
                beside: rsx! { span { class: "fts-w-note", "WAV · 24-bit native + 16-bit 44.1 kHz" } },
                // Its Escape, not the export window's under it.
                crate::dialogs::Escape { close: move |()| open.set(false) }
                Choices {
                    names: modes,
                    lit: vec![usize::from(sequence())],
                    disabled: busy(),
                    mark: "masters",
                    onpick: move |mode| {
                        sequence.set(mode == 1);
                        status.set(String::new());
                    },
                }
                if !sequence() && !files.is_empty() {
                    div { class: "fts-w-list well", style: "max-height:132px;",
                        for (path , title , track) in files.iter().cloned() {
                            Item {
                                key: "{path}",
                                lit: fields.read()[0] == path,
                                onpress: {
                                    let title = title.clone();
                                    move |()| if !busy() { choose(path.clone(), title.clone(), track) }
                                },
                                span { class: "fts-w-item-name", "{title}" }
                            }
                        }
                    }
                }
                if sequence() && let Some(limit) = album_limit() {
                    div { class: "fts-w-note", "Album ceiling {limit:.1} dBTP" }
                }
                for (i , label) in LABELS.into_iter().enumerate().filter(|(i, _)| !sequence() || matches!(*i, 1 | 3 | 4 | 7)) {
                    div { key: "{i}", style: "flex:none; display:flex; align-items:center; gap:8px;",
                        span { class: "fts-w-note", style: "flex:none; width:104px;", "{label}" }
                        Field {
                            value: if i == 7 && sequence() && !custom() && let Some(limit) = album_limit() { format!("{limit:.1}") } else { fields.read()[i].clone() },
                            oninput: move |said| {
                                if i == 7 {
                                    custom.set(true);
                                }
                                fields.write()[i] = said;
                            },
                            onenter: move |()| start.call(()),
                            disabled: busy(),
                            aria_label: "{label}",
                            style: "flex:1 1 0;",
                        }
                        if i == 1 {
                            Button { disabled: busy(), onpress: browse, "Browse…" }
                        }
                    }
                }
                if !status.read().is_empty() {
                    div { style: "flex:0 1 auto; min-height:0; white-space:pre-wrap; max-height:25vh; overflow-y:auto;", "{status}" }
                }
                if elsewhere() {
                    div { style: "flex:none; display:flex;", Button { onpress: browse, "Choose folder…" } }
                }
                div { class: "fts-w-foot",
                    Button { onpress: move |()| open.set(false), "Close" }
                    Button { tone: Tone::Main, disabled: busy(), onpress: move |()| start.call(()), "Export both" }
                }
            }
        }
    }
}

/// What's typed for a master, in `fields`' order.
const LABELS: [&str; 8] = [
    "Float WAV",
    "Output folder",
    "Title",
    "Artist",
    "Album",
    "Track",
    "ISRC",
    "Ceiling dBTP",
];

/// The prepared album's ceiling, once one is prepared.
fn screen_ceiling(screen: &crate::screen::Screen) -> Option<f64> {
    screen.platform.hub.as_ref()?.borrow().engine().prepared_album()?.ceiling()
}
