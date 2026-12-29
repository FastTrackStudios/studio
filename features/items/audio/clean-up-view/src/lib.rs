//! **Clean Up**: the window that gets a recorded part ready to mix.
//! Silence between phrases, breaths and clicks, timing against the drums or
//! a lead, levels: a page each. What each would do is worked out as its
//! settings change and listed; a press goes there to hear it, a switch
//! leaves it alone; the button does the rest as one step.
//!
//! What's selected, what the engine answered and what the presses do are its
//! host's; its settings are its own, kept by the host ([`Kept`]) so that they
//! outlast it.

mod asks;

use std::rc::Rc;

use audio_editor_view::Number;
use dioxus::prelude::*;
use item_editing::{ArrangeRequest, Measure, Method, On, Report, Spot};
use project::ProjectState;
use track::TrackId;
use window_parts::{Button, Choices, Tick, Tone, look};

pub use asks::{Page, Settings};

/// A place found, for the host to show on the tracks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    pub track: TrackId,
    pub start: f64,
    pub end: f64,
    /// Switched off here: it stays as it is.
    pub left: bool,
}

/// What the engine said a request would do, by the number it was asked with.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Said {
    pub number: u64,
    pub report: Option<Result<Rc<Report>, String>>,
}

/// What was last asked, and of what recordings: asked again when either changes.
#[derive(Debug, Clone, PartialEq)]
struct Asked {
    request: ArrangeRequest,
    heard: asks::Heard,
}

/// What the window leaves with its host, to open again as it was: the page,
/// every setting, and what it last asked, with its number.
#[derive(Clone, Copy, PartialEq)]
pub struct Kept {
    pub page: Signal<Page>,
    pub settings: Signal<Settings>,
    asked: Signal<(u64, Option<Asked>)>,
}

impl Default for Kept {
    /// Made where signals are: in a component of the host's that outlasts
    /// the window.
    fn default() -> Kept {
        Kept {
            page: Signal::new(Page::Silence),
            settings: Signal::new(Settings::default()),
            asked: Signal::new((0, None)),
        }
    }
}

impl Kept {
    /// Another song is open: the tracks followed were the last one's, and
    /// so was what's been answered.
    pub fn forget_song(mut self) {
        self.settings.write().follow_grid();
        self.asked.write().1 = None;
    }
}

/// The most spots listed: past it the count says the rest.
const LISTED: usize = 400;

#[component]
pub fn CleanUp(
    project: ProjectState,
    /// What's selected.
    on: On,
    said: Said,
    kept: Kept,
    /// Work out what a request would do.
    ask: EventHandler<(u64, ArrangeRequest)>,
    apply: EventHandler<ArrangeRequest>,
    /// What's listed, whenever that changes; nothing once the window shuts.
    show: EventHandler<Vec<Shown>>,
    /// Go there, to hear it.
    go: EventHandler<f64>,
    /// Put the selected items' found sounds and cuts back.
    restore: EventHandler<On>,
) -> Element {
    let Kept {
        mut page,
        settings,
        mut asked,
    } = kept;
    let mut leave = use_signal(Vec::<f64>::new);
    // Shown without the places left out, so they stay listed to switch back.
    let shown = settings.read().request(page(), on.clone(), &[]);
    let wanted = shown.clone();
    let heard = use_memo(use_reactive!(|project, wanted| asks::heard(&project, &wanted)));
    let heard = heard();
    let nothing = on == On::default() || (on.items.is_empty() && on.tracks.is_empty());
    // Asked again whenever the page, a setting, the selection or what's
    // recorded there changes it. The places left alone are times: they'd be
    // others' after that.
    use_effect(use_reactive!(|(wanted, heard, nothing)| {
        let wanted = Asked { request: wanted, heard };
        let (last, same) = {
            let asked = asked.read();
            (asked.0, asked.1.as_ref() == Some(&wanted))
        };
        if !nothing && !same {
            let request = wanted.request.clone();
            asked.set((last + 1, Some(wanted)));
            leave.set(Vec::new());
            ask.call((last + 1, request));
        }
    }));
    let current = said.number == asked.read().0 && !nothing;
    let report = said.report.as_ref().filter(|_| current);
    let spots: Vec<Spot> = match report {
        Some(Ok(report)) => report.spots.clone(),
        _ => Vec::new(),
    };
    let listed: Vec<Shown> = spots
        .iter()
        .map(|spot| Shown {
            track: spot.track,
            start: spot.start.min(spot.to.unwrap_or(spot.start)),
            end: spot.end.max(spot.to.unwrap_or(spot.end)),
            left: asks::left(&leave.read(), spot),
        })
        .collect();
    use_effect(use_reactive!(|(listed,)| show.call(listed)));
    use_drop(move || show.call(Vec::new()));
    let doing = spots.iter().filter(|spot| !asks::left(&leave.read(), spot)).count();
    let (count, warn) = match report {
        _ if nothing => ("Nothing selected".to_owned(), false),
        None => ("Listening…".to_owned(), false),
        Some(Err(why)) => (why.clone(), true),
        Some(Ok(report)) => (summed(report, page(), doing), false),
    };
    let says = if warn { look::WARN } else { look::SECOND };
    let ready = matches!(report, Some(Ok(_)));
    let request = settings.read().request(page(), on.clone(), &leave.read());
    // Only the pages whose edits can be told place by place.
    let choosable = matches!(page(), Page::Breaths | Page::Tighten);
    rsx! {
        div {
            "data-clean-up": "",
            style: "width:100%; height:100%; display:flex; flex-direction:column; background:{look::PANEL}; color:{look::TEXT}; font-size:12px;",
            div { style: "flex:none; height:44px; padding:0 12px; display:flex; align-items:center; gap:8px; border-bottom:1px solid {look::LINE};",
                Choices {
                    names: Page::ALL.map(|one| one.name().to_owned()).to_vec(),
                    lit: Page::ALL.iter().position(|one| *one == page()).into_iter().collect::<Vec<_>>(),
                    mark: "clean-up",
                    onpick: move |n: usize| if let Some(one) = Page::ALL.get(n) { page.set(*one) },
                }
                div { style: "flex:1;" }
                Button { disabled: nothing, onpress: { let on = on.clone(); move |()| restore.call(on.clone()) }, "Put Back" }
            }
            div { style: "flex:none; padding:12px; display:flex; flex-wrap:wrap; gap:8px 18px; border-bottom:1px solid {look::LINE};",
                PageSettings { page: page(), settings, project: project.clone() }
            }
            div { "data-found": "{spots.len()}", style: "flex:1; min-height:0; overflow-y:auto; padding:4px 0;",
                for (n , spot) in spots.iter().take(LISTED).cloned().enumerate() {
                    FoundRow {
                        key: "{n}",
                        place: asks::bar_and_beat(&project, spot.start),
                        track: project.tracks.get(spot.track).map(|track| track.name.clone()).unwrap_or_default(),
                        left: asks::left(&leave.read(), &spot),
                        choosable,
                        spot: spot.clone(),
                        go,
                        onswitch: move |()| {
                            let at = asks::place(&spot);
                            let mut leave = leave.write();
                            match leave.iter().position(|left| (left - at).abs() < 0.001) {
                                Some(n) => drop(leave.remove(n)),
                                None => leave.push(at),
                            }
                        },
                    }
                }
            }
            div { style: "flex:none; height:48px; padding:0 12px; display:flex; align-items:center; gap:12px; border-top:1px solid {look::LINE};",
                span { "data-clean-up-says": "", style: "flex:1; color:{says};", "{count}" }
                Button {
                    tone: Tone::Main,
                    disabled: !ready || (choosable && doing == 0),
                    onpress: move |()| {
                        apply.call(request.clone());
                        // What's still to be found once that's done.
                        let number = asked.peek().0 + 1;
                        asked.write().0 = number;
                        leave.set(Vec::new());
                        ask.call((number, shown.clone()));
                    },
                    "{page().verb()}"
                }
            }
        }
    }
}

/// What the report comes to, in a line.
fn summed(report: &Report, page: Page, doing: usize) -> String {
    match (&report.tightness, page) {
        (Some(tight), _) => format!(
            "{doing} of {} notes move · {:.1} ms off now, {:.1} ms after",
            tight.notes, tight.before_ms, tight.after_ms
        ),
        (None, Page::Silence) => format!(
            "{} silences, {:.1} s",
            report.spots.len(),
            report.spots.iter().map(|spot| spot.end - spot.start).sum::<f64>()
        ),
        (None, Page::Level) => format!("{} items change", report.changed),
        (None, _) => format!("{doing} of {} found", report.spots.len()),
    }
}

/// One place found: press to go there, switch it off to leave it alone.
#[component]
fn FoundRow(
    place: String,
    track: String,
    left: bool,
    choosable: bool,
    spot: Spot,
    go: EventHandler<f64>,
    onswitch: EventHandler<()>,
) -> Element {
    let ink = if left { look::SECOND } else { look::TEXT };
    let start = spot.start;
    // Unsure ones say so: they're the ones to hear.
    let unsure = if spot.sure < 0.5 { "?" } else { "" };
    rsx! {
        div {
            "data-found-row": "{spot.what}",
            style: "height:30px; padding:0 12px; display:flex; align-items:center; gap:12px; color:{ink}; cursor:pointer;",
            onclick: move |_| go.call(start),
            if choosable {
                // A press on it isn't one on the row.
                span { style: "flex:none;", onclick: move |event| event.stop_propagation(),
                    Tick { on: !left, label: "", ontick: move |_| onswitch.call(()), "data-found-switch": "{!left}", aria_label: "{spot.what} at {place}" }
                }
            }
            span { style: "flex:none; width:64px; font-variant-numeric:tabular-nums;", "{place}" }
            span { style: "flex:none; width:70px;", "{spot.what}{unsure}" }
            span { style: "flex:1; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; color:{look::SECOND};", "{track}" }
            span { style: "flex:none; font-variant-numeric:tabular-nums;", "{asks::comes_to(&spot)}" }
        }
    }
}

/// A setting's name and what sets it.
#[component]
fn Row(name: &'static str, children: Element) -> Element {
    rsx! {
        div { style: "display:flex; align-items:center; gap:8px; height:28px;",
            span { class: "fts-w-note", "{name}" }
            {children}
        }
    }
}

#[component]
fn PageSettings(page: Page, mut settings: Signal<Settings>, project: ProjectState) -> Element {
    let now = settings.read().clone();
    let number =
        |name: &'static str, value: f64, home: f64, range: (f64, f64), step: f64, unit: &'static str, set: fn(&mut Settings, f64)| {
            rsx! {
                Row { name,
                    Number { name: "{name}", value, home, range, per_px: step, step, unit, onset: move |to| set(&mut settings.write(), to) }
                }
            }
        };
    let home = Settings::default();
    match page {
        Page::Silence => rsx! {
            Row { name: "Threshold",
                Tick { on: now.threshold_db.is_none(), label: "Auto", ontick: move |auto: bool| settings.write().threshold_db = (!auto).then_some(-48.0) }
                if let Some(db) = now.threshold_db {
                    Number { name: "Threshold", value: db, home: -48.0, range: (-90.0, -6.0), per_px: 0.5, step: 0.5, unit: " dB", onset: move |to| settings.write().threshold_db = Some(to) }
                }
            }
            {number("Shortest silence", now.least_ms, home.least_ms, (20.0, 5_000.0), 10.0, " ms", |settings, to| settings.least_ms = to)}
            {number("Keep before", now.before_ms, home.before_ms, (0.0, 1_000.0), 1.0, " ms", |settings, to| settings.before_ms = to)}
            {number("Keep after", now.after_ms, home.after_ms, (0.0, 2_000.0), 1.0, " ms", |settings, to| settings.after_ms = to)}
        },
        Page::Breaths => rsx! {
            {number("Breaths", now.breaths_db, home.breaths_db, (asks::CUT, 0.0), 0.5, " dB", |settings, to| settings.breaths_db = to)}
            {number("Clicks", now.clicks_db, home.clicks_db, (asks::CUT, 0.0), 0.5, " dB", |settings, to| settings.clicks_db = to)}
            {number("Noise", now.noise_db, home.noise_db, (asks::CUT, 0.0), 0.5, " dB", |settings, to| settings.noise_db = to)}
            {number("Sensitivity", now.sensitivity, home.sensitivity, (0.0, 100.0), 1.0, " %", |settings, to| settings.sensitivity = to)}
        },
        Page::Tighten => rsx! {
            Row { name: "To",
                Choices {
                    names: vec!["Drums".to_owned(), "Grid".to_owned()],
                    lit: if now.follow.is_empty() { vec![1] } else if now.lead { vec![] } else { vec![0] },
                    mark: "to",
                    onpick: {
                        let project = project.clone();
                        move |n: usize| {
                            let mut settings = settings.write();
                            match n {
                                0 => (settings.follow, settings.lead) = (kick_and_snare(&project), false),
                                _ => settings.follow.clear(),
                            }
                        }
                    },
                }
                Follow { settings, project: project.clone() }
            }
            Row { name: "By",
                Choices {
                    names: vec!["Slice".to_owned(), "Stretch".to_owned()],
                    lit: vec![usize::from(now.method == Method::Stretch)],
                    mark: "by",
                    onpick: move |n: usize| settings.write().method = if n == 0 { Method::Slice } else { Method::Stretch },
                }
            }
            {number("Strength", now.strength, home.strength, (0.0, 100.0), 1.0, " %", |settings, to| settings.strength = to)}
            {number("Furthest", now.window_ms.unwrap_or(now.window_home()), now.window_home(), (5.0, 250.0), 1.0, " ms", |settings, to| {
                settings.window_ms = (to != settings.window_home()).then_some(to);
            })}
            {number("Sensitivity", now.sensitivity, home.sensitivity, (0.0, 100.0), 1.0, " %", |settings, to| settings.sensitivity = to)}
        },
        Page::Level => rsx! {
            {number("Level", now.level_db, home.level_db, (-60.0, 0.0), 0.5, " dB", |settings, to| settings.level_db = to)}
            Row { name: "By",
                Choices {
                    names: vec!["Average".to_owned(), "Peak".to_owned()],
                    lit: vec![usize::from(now.by == Measure::Peak)],
                    mark: "by",
                    onpick: move |n: usize| settings.write().by = if n == 0 { Measure::Average } else { Measure::Peak },
                }
            }
            Tick { on: now.together, label: "Keep their balance", ontick: move |together: bool| settings.write().together = together }
        },
    }
}

/// The track a part follows as its lead: stepped through with the arrows.
#[component]
fn Follow(mut settings: Signal<Settings>, project: ProjectState) -> Element {
    let parts = parts(&project);
    let now = settings.read().clone();
    let at = now
        .follow
        .first()
        .filter(|_| now.lead)
        .and_then(|lead| parts.iter().position(|(id, _)| id == lead));
    let name = at.map_or_else(|| "Lead part".to_owned(), |at| parts[at].1.clone());
    let tracks: Vec<TrackId> = parts.iter().map(|(id, _)| *id).collect();
    let step = move |by: isize| {
        if tracks.is_empty() {
            return;
        }
        let next = at.map_or(0, |at| (at as isize + by).rem_euclid(tracks.len() as isize) as usize);
        let mut settings = settings.write();
        (settings.follow, settings.lead) = (vec![tracks[next]], true);
    };
    let (mut back, mut on) = (step.clone(), step.clone());
    let mut pick = step;
    rsx! {
        Button { bar: true, title: "Part before", aria_label: "Part before", onpress: move |()| back(-1), "‹" }
        Button {
            bar: true,
            tone: if now.lead { Tone::Main } else { Tone::Plain },
            style: "min-width:120px;",
            title: "Lead part",
            onpress: move |()| pick(0),
            "{name}"
        }
        Button { bar: true, title: "Part after", aria_label: "Part after", onpress: move |()| on(1), "›" }
    }
}

/// The tracks with something recorded on them, each named with its folder
/// when the name alone says too little ("L / Main").
fn parts(project: &ProjectState) -> Vec<(TrackId, String)> {
    let named = |id: TrackId| project.tracks.get(id).map(|track| track.name.clone());
    project
        .tracks
        .all()
        .iter()
        .filter(|track| project.items.on(track.id).any(|item| item.data.contains_key("source")))
        .map(|track| {
            let alone = project.tracks.all().iter().filter(|other| other.name == track.name).count() == 1;
            let folder = track
                .parent
                .filter(|_| !alone)
                .and_then(named)
                .map(|folder| format!("{folder} / "))
                .unwrap_or_default();
            let name = if !alone && folder.is_empty() {
                format!("{} · {}", track.name, track.id.0)
            } else {
                format!("{folder}{}", track.name)
            };
            (track.id, name)
        })
        .collect()
}

/// The kick's and the snare's close mics, by name: what a bass or a guitar
/// follows. A trigger or a "Kick - Song" reference isn't one of them.
fn kick_and_snare(project: &ProjectState) -> Vec<TrackId> {
    let recorded = |id: TrackId| project.items.on(id).next().is_some();
    let of = |drum: &str, mics: [&str; 2]| {
        let drum = drum.to_lowercase();
        project
            .tracks
            .all()
            .iter()
            .filter(|track| recorded(track.id))
            .find(|track| {
                let name = track.name.to_lowercase();
                let folder = track
                    .parent
                    .and_then(|parent| project.tracks.get(parent))
                    .map(|parent| parent.name.to_lowercase())
                    .unwrap_or_default();
                mics.iter()
                    .any(|mic| name == format!("{drum} {mic}") || (folder == drum && name == *mic))
                    || name == drum
            })
            .map(|track| track.id)
    };
    [of("Kick", ["in", "out"]), of("Snare", ["top", "bottom"])]
        .into_iter()
        .flatten()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use project::ProjectAction;
    use track::{Track, TrackAction};

    #[test]
    fn the_drums_followed_are_the_close_mics_whatever_the_folders_are_called() {
        let track = |id: u64, name: &str, parent: Option<u64>| {
            ProjectAction::Track(TrackAction::AddTrack {
                track: Track {
                    parent: parent.map(TrackId),
                    ..Track::new(TrackId(id), name)
                },
            })
        };
        let item = |id: u64| {
            ProjectAction::Item(item::ItemAction::AddItem {
                item: audio_item::AudioItem::new("a.wav").item(item::ItemId(id), TrackId(id), 0.0, 1.0),
            })
        };
        let project = ProjectState::default()
            .apply_all(&[
                track(1, "Kick - Song", None),
                track(2, "Kick", None),
                track(3, "In", Some(2)),
                track(4, "Snare", None),
                track(5, "Top", Some(4)),
                track(6, "In", None),
                item(1),
                item(3),
                item(5),
                item(6),
            ])
            .unwrap();
        assert_eq!(kick_and_snare(&project), [TrackId(3), TrackId(5)]);
        assert_eq!(parts(&project)[1].1, "Kick / In");
        assert_eq!(parts(&project)[3].1, "In · 6");
    }
}
