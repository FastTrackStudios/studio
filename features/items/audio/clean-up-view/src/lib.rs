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
use components::Press;
use dioxus::prelude::*;
use item_editing::{ArrangeRequest, Measure, Method, On, Report, Spot};
use project::ProjectState;
use track::TrackId;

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
    let look = theme::current::use_look();
    let chrome = &look.chrome;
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
    let says = if warn { chrome.text_bright.css() } else { chrome.text_dim.css() };
    let ready = matches!(report, Some(Ok(_)));
    let request = settings.read().request(page(), on.clone(), &leave.read());
    // Only the pages whose edits can be told place by place.
    let choosable = matches!(page(), Page::Breaths | Page::Tighten);
    rsx! {
        div {
            "data-clean-up": "",
            style: "width:100%; height:100%; display:flex; flex-direction:column; background:{chrome.surface.css()}; color:{chrome.text.css()}; font-size:12px;",
            div { style: "flex:none; height:44px; padding:0 12px; display:flex; align-items:center; gap:4px; border-bottom:1px solid {chrome.border.css()};",
                for one in Page::ALL {
                    Press { key: "{one.name()}", name: "{one.name()}", word: "{one.name()}", on: page() == one, onpress: move |()| page.set(one) }
                }
                div { style: "flex:1;" }
                Press { name: "Put Back", word: "Put Back", off: nothing, onpress: { let on = on.clone(); move |()| restore.call(on.clone()) } }
            }
            div { style: "flex:none; padding:12px; display:flex; flex-wrap:wrap; gap:10px 18px; border-bottom:1px solid {chrome.border.css()};",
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
            div { style: "flex:none; height:48px; padding:0 12px; display:flex; align-items:center; gap:12px; border-top:1px solid {chrome.border.css()};",
                span { "data-clean-up-says": "", style: "flex:1; color:{says};", "{count}" }
                Press { name: "{page().verb()}", word: "{page().verb()}", on: ready, off: !ready || (choosable && doing == 0), onpress: move |()| {
                    apply.call(request.clone());
                    // What's still to be found once that's done.
                    let number = asked.peek().0 + 1;
                    asked.write().0 = number;
                    leave.set(Vec::new());
                    ask.call((number, shown.clone()));
                } }
            }
        }
    }
}

/// What the report comes to, in a line.
fn summed(report: &Report, page: Page, doing: usize) -> String {
    match (&report.tightness, page) {
        (Some(tight), Page::Tempo) => {
            let played = report.tempo.map_or_else(String::new, |played| {
                format!("{:.1} BPM ({:.0}–{:.0}) · ", played.bpm, played.slowest, played.fastest)
            });
            format!(
                "{played}{} beats · {:.0} ms off now, {:.0} ms after",
                tight.notes, tight.before_ms, tight.after_ms
            )
        }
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
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let ink = if left { chrome.text_dim.css() } else { chrome.text_bright.css() };
    let faded = if left { "0.5" } else { "1" };
    let lamp = if left { "transparent".to_owned() } else { chrome.accent.css() };
    let start = spot.start;
    // Unsure ones say so: they're the ones to hear.
    let unsure = if spot.sure < 0.5 { "?" } else { "" };
    rsx! {
        div {
            "data-found-row": "{spot.what}",
            style: "height:30px; padding:0 12px; display:flex; align-items:center; gap:12px; color:{ink}; opacity:{faded}; cursor:pointer;",
            onclick: move |_| go.call(start),
            if choosable {
                div {
                    "data-found-switch": "{!left}",
                    role: "switch",
                    "aria-label": "{spot.what} at {place}",
                    style: "flex:none; width:30px; height:30px; display:flex; align-items:center; justify-content:center;",
                    onclick: move |event| {
                        event.stop_propagation();
                        onswitch.call(());
                    },
                    div { style: "width:12px; height:12px; border-radius:3px; border:1px solid {chrome.accent.css()}; background:{lamp};" }
                }
            }
            span { style: "flex:none; width:64px; font-variant-numeric:tabular-nums;", "{place}" }
            span { style: "flex:none; width:70px; color:{chrome.text.css()};", "{spot.what}{unsure}" }
            span { style: "flex:1; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; color:{chrome.text_dim.css()};", "{track}" }
            span { style: "flex:none; font-variant-numeric:tabular-nums;", "{asks::comes_to(&spot)}" }
        }
    }
}

/// A setting's name and what sets it.
#[component]
fn Row(name: &'static str, children: Element) -> Element {
    let look = theme::current::use_look();
    rsx! {
        div { style: "display:flex; align-items:center; gap:8px; height:28px;",
            span { style: "color:{look.chrome.text_dim.css()};", "{name}" }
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
                Press { name: "Auto", word: "Auto", on: now.threshold_db.is_none(), onpress: move |()| {
                    let mut settings = settings.write();
                    settings.threshold_db = if settings.threshold_db.is_none() { Some(-48.0) } else { None };
                } }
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
                Press { name: "Drums", word: "Drums", on: !now.follow.is_empty() && !now.lead, onpress: { let project = project.clone(); move |()| {
                    let mut settings = settings.write();
                    (settings.follow, settings.lead) = (kick_and_snare(&project), false);
                } } }
                Press { name: "Grid", word: "Grid", on: now.follow.is_empty(), onpress: move |()| settings.write().follow.clear() }
                Follow { settings, project: project.clone() }
            }
            Row { name: "By",
                Press { name: "Slice", word: "Slice", on: now.method == Method::Slice, onpress: move |()| settings.write().method = Method::Slice }
                Press { name: "Stretch", word: "Stretch", on: now.method == Method::Stretch, onpress: move |()| settings.write().method = Method::Stretch }
            }
            {number("Strength", now.strength, home.strength, (0.0, 100.0), 1.0, " %", |settings, to| settings.strength = to)}
            {number("Furthest", now.window_ms.unwrap_or(now.window_home()), now.window_home(), (5.0, 250.0), 1.0, " ms", |settings, to| {
                settings.window_ms = (to != settings.window_home()).then_some(to);
            })}
            {number("Sensitivity", now.sensitivity, home.sensitivity, (0.0, 100.0), 1.0, " %", |settings, to| settings.sensitivity = to)}
        },
        Page::Tempo => rsx! {
            {number("Played near", now.near.unwrap_or(project.tempo.bpm), project.tempo.bpm, (30.0, 300.0), 0.5, " BPM", |settings, to| settings.near = Some(to))}
            Row { name: "",
                Press { name: "As the song", word: "As the song", on: now.near.is_none(), onpress: move |()| settings.write().near = None }
                Press { name: "Half", word: "Half", onpress: { let bpm = project.tempo.bpm; move |()| {
                    let near = settings.peek().near.unwrap_or(bpm) / 2.0;
                    settings.write().near = Some(near.max(30.0));
                } } }
                Press { name: "Double", word: "Double", onpress: { let bpm = project.tempo.bpm; move |()| {
                    let near = settings.peek().near.unwrap_or(bpm) * 2.0;
                    settings.write().near = Some(near.min(300.0));
                } } }
            }
            {number("Strength", now.conform, home.conform, (0.0, 100.0), 1.0, " %", |settings, to| settings.conform = to)}
        },
        Page::Level => rsx! {
            {number("Level", now.level_db, home.level_db, (-60.0, 0.0), 0.5, if now.by == Measure::Lufs { " LUFS" } else { " dB" }, |settings, to| settings.level_db = to)}
            Row { name: "By",
                Press { name: "Integrated loudness", word: "LUFS", on: now.by == Measure::Lufs, onpress: move |()| settings.write().by = Measure::Lufs }
                Press { name: "Average", word: "Average", on: now.by == Measure::Average, onpress: move |()| settings.write().by = Measure::Average }
                Press { name: "Peak", word: "Peak", on: now.by == Measure::Peak, onpress: move |()| settings.write().by = Measure::Peak }
            }
            Press { name: "Keep their balance", word: "Keep their balance", on: now.together, onpress: move |()| {
                let mut settings = settings.write();
                settings.together = !settings.together;
            } }
        },
    }
}

/// The track a part follows as its lead: stepped through with the arrows.
#[component]
fn Follow(mut settings: Signal<Settings>, project: ProjectState) -> Element {
    let look = theme::current::use_look();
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
        Press { name: "Part before", word: "‹", onpress: move |()| back(-1) }
        div { style: "min-width:120px; text-align:center; color:{look.chrome.text_bright.css()};",
            Press { name: "Lead part", word: "{name}", on: now.lead, onpress: move |()| pick(0) }
        }
        Press { name: "Part after", word: "›", onpress: move |()| on(1) }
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

    thread_local! {
        static APPLIED: std::cell::RefCell<Vec<ArrangeRequest>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// Clean Up on its Tempo page, a drifting take's beats found.
    fn tempo_page() -> Element {
        let mut kept = use_hook(Kept::default);
        use_hook(|| kept.page.set(Page::Tempo));
        let mut said = use_signal(Said::default);
        let project = ProjectState::from_parts(
            [Track::new(TrackId(1), "Close")],
            [audio_item::AudioItem::new("a.wav").item(item::ItemId(1), TrackId(1), 0.0, 12.0)],
        );
        let on = On {
            tracks: vec![TrackId(1)],
            ..On::default()
        };
        let beats = (0..16_u32).map(|n| (f64::from(n) * 0.62 + 0.5, f64::from(n) * 0.5 + 0.5));
        let report = Rc::new(Report {
            tempo: Some(item_editing::Played {
                bpm: 97.4,
                slowest: 95.8,
                fastest: 103.6,
            }),
            tightness: Some(item_editing::Tight {
                notes: 16,
                moved: 15,
                before_ms: 212.0,
                after_ms: 0.4,
                worst_ms: 1.0,
                unsure: 1,
            }),
            spots: beats
                .map(|(at, to)| Spot {
                    track: TrackId(1),
                    what: "beat".into(),
                    start: at,
                    end: at,
                    to: Some(to),
                    db: None,
                    sure: if at > 9.0 { 0.3 } else { 1.0 },
                })
                .collect(),
            ..Report::default()
        });
        rsx! {
            style { "body {{ margin:0; font-family:sans-serif; }}" }
            div { style: "position:absolute; inset:0;",
                CleanUp {
                    project,
                    on,
                    said: said(),
                    kept,
                    ask: move |(number, _)| said.set(Said { number, report: Some(Ok(report.clone())) }),
                    apply: move |request| APPLIED.with_borrow_mut(|applied| applied.push(request)),
                    show: |_| {},
                    go: |_| {},
                    restore: |_| {},
                }
            }
        }
    }

    #[test]
    fn the_tempo_page_says_how_fast_it_was_played_and_conforms_from_half_of_it() {
        let mut window = headless_window::Headless::new(VirtualDom::new(tempo_page), (402, 874), 0.0);
        window.settle(1.0);
        assert!(window.find("[data-found=\"16\"]").is_some() && window.find("[data-found-row=beat]").is_some());
        if let Some(dir) = std::env::var_os("STUDIO_SHOTS") {
            headless_window::write_png(&std::path::PathBuf::from(dir).join("863-tempo.png"), &window.pixels()).unwrap();
        }
        for (n, name) in ["Half", "Conform"].into_iter().enumerate() {
            let at = window.middle(&format!(r#"[data-press="{name}"]"#)).unwrap();
            let now = 10.0 * (n + 1) as f64;
            window.down(at, now);
            window.up(at, now + 1.0);
            window.settle(now + 2.0);
        }
        let applied = APPLIED.take();
        assert!(
            matches!(applied.as_slice(), [ArrangeRequest::ConformToTempo { near: Some(near), strength, .. }] if *near == 60.0 && *strength == 1.0),
            "{applied:?}"
        );
    }
}
