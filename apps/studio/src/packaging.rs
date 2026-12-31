//! Collect: everything the song open needs and whether it's here, whatever
//! kind of thing it is; the song or the set copied with its recordings into
//! a folder or a zip for another computer; and such a package brought in.
//! Each is the action anybody else would send (`package.collect`,
//! `package.bring_in`), done off the window's thread.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use dioxus::prelude::*;
use package::{BroughtIn, Collected, Found, NeedKind, PackageAction, Place};
use studio_engine::Engine;
use window_parts::{Button, Choices, Tone};

use crate::folder_pick::{For, Pick};
use crate::screen::Screen;

/// How often what's here is looked at again.
const LOOKED_MS: u64 = 2_000;

/// What came of the last press: a line, and what wasn't in the package.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Said {
    pub line: String,
    pub left_out: Vec<Found>,
}

/// `n` songs.
fn songs(n: usize) -> String {
    if n == 1 { "1 song".into() } else { format!("{n} songs") }
}

fn size(bytes: u64) -> String {
    match bytes as f64 / 1e6 {
        mb if mb >= 1_000.0 => format!("{:.1} GB", mb / 1e3),
        mb if mb >= 1.0 => format!("{mb:.0} MB"),
        _ => format!("{} KB", bytes.div_ceil(1_000)),
    }
}

pub(crate) fn collected(made: Collected) -> Said {
    let lacks = if made.not_here.is_empty() {
        String::new()
    } else {
        format!(" · not on this computer: {}", made.not_here.join(", "))
    };
    Said {
        line: format!("{} · {} in {}{lacks}", songs(made.songs), size(made.bytes), made.path),
        left_out: made.left_out,
    }
}

pub(crate) fn brought_in(brought: BroughtIn) -> Said {
    let already = match brought.already.len() {
        0 => String::new(),
        n => format!(" · {n} already here, left alone"),
    };
    Said {
        line: format!("{} brought in{already}", songs(brought.songs.len())),
        left_out: brought.left_out,
    }
}

fn kind(kind: NeedKind) -> &'static str {
    match kind {
        NeedKind::Recording => "Recordings",
        NeedKind::PlugIn => "Plug-ins",
        NeedKind::Instrument => "Instruments",
        NeedKind::Model => "Models",
    }
}

const KINDS: [NeedKind; 4] = [NeedKind::Recording, NeedKind::PlugIn, NeedKind::Instrument, NeedKind::Model];

/// Each kind the song has any of: its name, how many there are, and those
/// worth a line. A recording that's here goes along and needs none.
pub(crate) fn listed(needs: &[Found]) -> Vec<(&'static str, usize, Vec<Found>)> {
    KINDS
        .into_iter()
        .filter_map(|of| {
            let all: Vec<&Found> = needs.iter().filter(|found| found.need.kind == of).collect();
            let shown = all.iter().filter(|found| of != NeedKind::Recording || found.place != Place::Here);
            (!all.is_empty()).then(|| (kind(of), all.len(), shown.copied().cloned().collect()))
        })
        .collect()
}

/// `work` done off the window's thread; nothing if it died.
pub(crate) async fn apart<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let job = std::thread::Builder::new().spawn(work).ok()?;
    while !job.is_finished() {
        futures_timer::Delay::new(Duration::from_millis(30)).await;
    }
    job.join().ok()
}

fn asked<T: serde::de::DeserializeOwned>(engine: &Engine, action: PackageAction) -> Result<T, String> {
    let by = session::Author::LOCAL;
    let answer = engine.run(actions::Request { by, action: action.into() });
    let answer = answer.map_err(|why| why.to_string())?.unwrap_or_default();
    serde_json::from_value(answer).map_err(|why| why.to_string())
}

#[component]
fn Needs(needs: Vec<Found>) -> Element {
    rsx! {
        for found in needs {
            {
                let why = match &found.place {
                    Place::Missing { why } => Some(why.clone()),
                    Place::Here | Place::Named => None,
                };
                let by = found.need.wanted_by.join(", ");
                rsx! {
                    div {
                        key: "{found.need.written}",
                        class: "fts-w-line",
                        "data-need": "{found.need.name}",
                        title: "{found.need.written}",
                        style: "flex:none; gap:12px;",
                        span { class: "fts-w-item-name", style: "white-space:nowrap;", "{found.need.name}" }
                        span { class: "fts-w-note", style: "flex:0 1 auto; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;", "{by}" }
                        if let Some(why) = why {
                            span { class: "fts-w-warn", style: "flex:none;", "{why}" }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(crate) fn PackagingHere() -> Element {
    let screen: Screen = use_context();
    let engine: Option<Arc<Engine>> = screen.platform.hub.as_ref().map(|hub| hub.borrow().engine().clone());
    let mut needs = use_signal(Vec::<Found>::new);
    let mut whole_set = use_signal(|| false);
    let mut zip = use_signal(|| false);
    let mut doing = use_signal(|| None::<&'static str>);
    let mut said = use_signal(|| None::<Result<Said, String>>);
    let looked = engine.clone();
    use_future(move || {
        let looked = looked.clone();
        async move {
            while let Some(engine) = looked.clone() {
                if let Some(now) = apart(move || engine.needs()).await
                    && *needs.peek() != now
                {
                    needs.set(now);
                }
                futures_timer::Delay::new(Duration::from_millis(LOOKED_MS)).await;
            }
        }
    });
    let set = screen.set.read().clone();
    let has_set = !set.songs.is_empty();
    let of_set = has_set && whole_set();
    let setlist = move || {
        let hub = screen.platform.hub.as_ref()?.borrow();
        let performance = setlist::SetPerformer::performance(&*hub.engine().performer()?)?;
        Some(performance.setlist.0)
    };
    let setlist = use_callback(move |()| setlist());
    let does = {
        let engine = engine.clone();
        use_callback(move |(busy, action): (&'static str, PackageAction)| {
            let Some(engine) = engine.clone().filter(|_| doing.peek().is_none()) else {
                return;
            };
            doing.set(Some(busy));
            said.set(None);
            spawn(async move {
                let made = apart(move || match action {
                    PackageAction::BringIn { .. } => asked(&engine, action).map(brought_in),
                    PackageAction::Collect { .. } | PackageAction::CheckPackage { .. } => asked(&engine, action).map(collected),
                });
                let made = made.await.unwrap_or_else(|| Err("it stopped before it was done".into()));
                said.set(Some(made));
                doing.set(None);
            });
        })
    };
    let to = use_callback(move |folder: PathBuf| {
        let setlist = if of_set { setlist.call(()) } else { None };
        let action = PackageAction::Collect {
            setlist,
            to: folder.display().to_string(),
            zip: *zip.peek(),
        };
        does.call(("Collecting…", action));
    });
    let from = use_callback(move |at: PathBuf| {
        let at = at.display().to_string();
        does.call(("Bringing in…", PackageAction::BringIn { at }));
    });
    let screen: Screen = use_context();
    let mut picking = screen.picking;
    let mut pick = move |what| {
        picking.set(Some(Pick {
            what,
            at: std::env::home_dir().unwrap_or_else(|| "/".into()),
        }));
    };
    let busy = doing().is_some() || engine.is_none();
    let listed = listed(&needs.read());
    rsx! {
        div { class: "fts-w-panel", "data-packaging": "true",
            div { class: "fts-w-list-head",
                span { class: "fts-w-list-title", "This song needs" }
                if !has_set {
                    span { class: "fts-w-list-count", "Recordings go along; the rest is named" }
                }
            }
            div { class: "fts-w-lines",
                if listed.is_empty() {
                    div { class: "fts-w-none", "Nothing but itself" }
                }
                for (name , count , lines) in listed {
                    div { key: "{name}", style: "flex:none;",
                        div { class: "fts-w-columns", "data-needs": "{name}", span { style: "flex:1 1 0;", "{name}" } span { "{count}" } }
                        Needs { needs: lines }
                    }
                }
            }
            div { style: "flex:none; display:flex; flex-direction:column; gap:10px; padding:10px 12px; border-top:1px solid #2a2c31;",
                match said() {
                    Some(Ok(said)) => rsx! {
                        div { "data-packaging-said": "true", style: "overflow-wrap:anywhere;", "{said.line}" }
                        if !said.left_out.is_empty() {
                            div { class: "fts-w-note", "Not in it, to be had from their makers:" }
                            div { class: "fts-w-list well", style: "max-height:120px;", Needs { needs: said.left_out } }
                        }
                    },
                    Some(Err(why)) => rsx! {
                        div { class: "fts-w-warn", "data-packaging-said": "true", style: "overflow-wrap:anywhere;", "{why}" }
                    },
                    None => rsx! {},
                }
                div { style: "display:flex; flex-wrap:wrap; align-items:center; gap:8px;",
                    if has_set {
                        Choices {
                            names: vec!["This song".to_owned(), "Whole set".to_owned()],
                            lit: vec![usize::from(of_set)],
                            disabled: busy,
                            mark: "collect",
                            onpick: move |n| whole_set.set(n == 1),
                        }
                    }
                    Choices {
                        names: vec!["Folder".to_owned(), "One .zip".to_owned()],
                        lit: vec![usize::from(zip())],
                        disabled: busy,
                        mark: "collect",
                        onpick: move |n| zip.set(n == 1),
                    }
                    span { style: "flex:1 1 0;" }
                    Button { disabled: busy, "data-packaging-do": "bring-in", onpress: move |()| pick(For::Package(from)), "Bring in…" }
                    Button {
                        tone: Tone::Main,
                        disabled: busy,
                        "data-packaging-do": "collect",
                        onpress: move |()| pick(For::Masters(to)),
                        if let Some(doing) = doing() { "{doing}" } else { "Collect…" }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use package::Need;

    fn found(kind: NeedKind, name: &str, place: Place) -> Found {
        Found {
            need: Need {
                kind,
                name: name.into(),
                written: name.into(),
                wanted_by: vec!["Keys".into()],
                blocks: Vec::new(),
            },
            place,
        }
    }

    #[test]
    fn recordings_that_are_here_are_counted_and_the_rest_has_a_line_each() {
        let gone = Place::Missing { why: "gone".into() };
        let needs = [
            found(NeedKind::Recording, "a.wav", Place::Here),
            found(NeedKind::Recording, "b.wav", gone),
            found(NeedKind::PlugIn, "Reverb", Place::Here),
        ];
        let listed: Vec<_> = listed(&needs)
            .into_iter()
            .map(|(kind, count, lines)| (kind, count, lines.into_iter().map(|line| line.need.name).collect::<Vec<_>>()))
            .collect();
        assert_eq!(
            listed,
            [
                ("Recordings", 2, vec!["b.wav".to_owned()]),
                ("Plug-ins", 1, vec!["Reverb".to_owned()])
            ]
        );
    }

    #[test]
    fn what_was_made_says_how_big_where_and_what_it_lacks() {
        let made = Collected {
            path: "/out/Gig.zip".into(),
            songs: 2,
            bytes: 1_250_000_000,
            left_out: Vec::new(),
            not_here: vec!["Three".into()],
        };
        assert_eq!(
            collected(made).line,
            "2 songs · 1.2 GB in /out/Gig.zip · not on this computer: Three"
        );
        let brought = BroughtIn {
            songs: vec!["/songs/One".into()],
            already: vec!["/songs/Two".into()],
            ..BroughtIn::default()
        };
        assert_eq!(brought_in(brought).line, "1 song brought in · 1 already here, left alone");
        assert_eq!((size(0), size(900), size(2_400_000)), ("0 KB".into(), "1 KB".into(), "2 MB".into()));
    }
}
