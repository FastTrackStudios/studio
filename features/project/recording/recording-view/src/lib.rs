//! The page a recording is made and gone through on, on a phone, a tablet
//! and a computer: what's armed and how late each input is heard, how
//! recording starts, the room on the disk, and every pass recorded, the
//! latest first, to hear, choose, keep or turn down. What was found after a
//! crash is first, to keep or take away.
//!
//! What it says is [`model::shown`]'s, from plain values; what a press asks
//! for is a function of [`press`], one a control: the project's own actions,
//! so a key and a script do the same.

pub mod model;
pub mod press;
#[cfg(test)]
mod tests;

use dioxus::prelude::*;
use project::ProjectState;
use recording::{ClickWhen, LanePolicy, RecordMode};

use model::{Armable, Pass, Room, Running, Shown, Verdict};
use press::Ask;

/// Narrower than this it's one column, a phone's.
const TWO: f64 = 700.0;

/// `1:05`, or `1:02:05`.
fn clock(seconds: f64) -> String {
    let whole = seconds.max(0.0) as u64;
    let (hours, minutes, seconds) = (whole / 3_600, whole / 60 % 60, whole % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

/// How long the disk lasts, in words.
fn lasts(seconds: u64) -> String {
    match seconds {
        0..120 => format!("{seconds} seconds"),
        120..7_200 => format!("{} minutes", seconds / 60),
        _ => format!("{} hours", seconds / 3_600),
    }
}

/// The page over `project`, `width` px wide till it's measured. What's
/// pressed goes to `on_ask`.
#[component]
pub fn TakesPage(project: ReadSignal<ProjectState>, shown: ReadSignal<Shown>, width: f64, on_ask: EventHandler<Ask>) -> Element {
    let mut drawn = use_signal(|| None::<f64>);
    let columns = if drawn().unwrap_or(width) < TWO { "one" } else { "two" };
    let page = shown.read();
    let recovered = page.passes.iter().filter(|pass| pass.recovered).count();
    rsx! {
        style { {include_str!("recording.css")} }
        div {
            class: "rv {columns}",
            "data-takes-page": columns,
            onresize: move |event| {
                if let Ok(size) = event.get_content_box_size()
                    && size.width > 1.0
                    && *drawn.peek() != Some(size.width)
                {
                    drawn.set(Some(size.width));
                }
            },
            Now { page: page.clone(), on_ask }
            div { class: "rv-columns",
                div { class: "rv-column",
                    How { page: page.clone(), on_ask }
                    Inputs { tracks: page.tracks.clone(), on_ask }
                }
                div { class: "rv-column",
                    if recovered > 0 {
                        div { class: "rv-note", role: "status", "data-takes-recovered": "{recovered}",
                            if recovered == 1 { "A take was put back after the last recording was cut off." }
                            else { "{recovered} takes were put back after the last recording was cut off." }
                        }
                    }
                    if page.passes.is_empty() {
                        p { class: "rv-none", "Nothing has been recorded in this song yet." }
                    }
                    for pass in page.passes.iter() {
                        PassCard { key: "{pass.id.0.0}", project, pass: pass.clone(), on_ask }
                    }
                }
            }
        }
    }
}

/// Whether it records, and what for: over everything.
#[component]
fn Now(page: Shown, on_ask: EventHandler<Ask>) -> Element {
    let armed = page.armed();
    let says = match page.running {
        Some(Running::Lead) => "Leading in".to_owned(),
        Some(Running::Pass(pass)) => format!("Recording, pass {pass}"),
        Some(Running::Out) => "Past the punch".to_owned(),
        None if armed == 0 => "Nothing is armed".to_owned(),
        None if armed == 1 => "1 track armed".to_owned(),
        None => format!("{armed} tracks armed"),
    };
    let running = page.running.is_some();
    rsx! {
        div { class: if running { "rv-now on" } else { "rv-now" }, "data-takes-now": "{says}",
            b { "{says}" }
            if running {
                button { "data-takes": "restart", aria_label: "Throw this recording away and start it again", onclick: move |_| on_ask.call(Ask::Restart), "Start again" }
            }
            button { class: "record", "data-takes": "record", aria_pressed: "{running}",
                disabled: !running && (armed == 0 || page.room == Room::Full),
                onclick: move |_| on_ask.call(Ask::Record),
                if running { "Stop" } else { "Record" }
            }
        }
        if let Some(left) = page.seconds_left {
            {
                let (class, words) = match page.room {
                    Room::Enough => ("rv-disk", format!("{} · room for {}", page.depth, lasts(left))),
                    Room::Low => ("rv-disk low", format!("The disk is nearly full: room for {}", lasts(left))),
                    Room::Full => ("rv-disk full", "The disk is full: nothing more can be recorded".to_owned()),
                };
                rsx! { div { class, "data-takes-disk": "", "{words}" } }
            }
        }
    }
}

/// How recording starts and where takes go.
#[component]
fn How(page: Shown, on_ask: EventHandler<Ask>) -> Element {
    let settings = page.settings;
    let pre_roll = match settings.pre_roll.measures {
        1.0 => "Pre-roll, 1 bar".to_owned(),
        measures if measures > 0.0 => format!("Pre-roll, {measures} bars"),
        _ => "Pre-roll".to_owned(),
    };
    let click = match settings.click {
        ClickWhen::Always => "always",
        ClickWhen::CountIn => "count-in only",
        ClickWhen::PreRoll => "pre-roll only",
        ClickWhen::Recording => "recording only",
    };
    let lanes = match settings.lanes {
        LanePolicy::LowestFree => "first free lane",
        LanePolicy::AlwaysNew => "a new lane each",
    };
    rsx! {
        match settings.mode {
            RecordMode::Normal => rsx! {},
            RecordMode::Punch { start, end } => rsx! { p { class: "rv-mode", "Only records from {clock(start)} to {clock(end)}" } },
            RecordMode::Loop { start, end } => rsx! { p { class: "rv-mode", "A pass each time round, {clock(start)} to {clock(end)}" } },
        }
        div { class: "rv-how",
            button { "data-takes": "pre-roll", aria_pressed: "{settings.pre_roll.on}", onclick: move |_| on_ask.call(press::pre_roll(&settings)), "{pre_roll}" }
            button { "data-takes": "count-in", aria_pressed: "{settings.pre_roll.count_in}", onclick: move |_| on_ask.call(press::count_in(&settings)), "Count in" }
            button { "data-takes": "click", onclick: move |_| on_ask.call(press::next_click(&settings)), "Click: {click}" }
            button { "data-takes": "lanes", onclick: move |_| on_ask.call(press::other_lanes(&settings)), "Takes: {lanes}" }
        }
    }
}

#[component]
fn Inputs(tracks: Vec<Armable>, on_ask: EventHandler<Ask>) -> Element {
    let none = tracks.is_empty();
    let all = !none && tracks.iter().all(|track| track.armed);
    rsx! {
        div { class: "rv-head",
            b { "Inputs" }
            button { "data-takes": "arm-all", disabled: none, onclick: move |_| on_ask.call(press::arm_all(!all)),
                if all { "Disarm all" } else { "Arm all" }
            }
        }
        for row in tracks {
            button { key: "{row.track.0}", class: "rv-input", "data-takes": "arm-{row.track.0}", aria_label: "Arm {row.name}", aria_pressed: "{row.armed}",
                onclick: move |_| on_ask.call(press::arm(row.track, !row.armed)),
                i {}
                span { class: "n",
                    "{row.name}"
                    small { "{row.input}" }
                    if let Some(why) = row.late.as_ref().filter(|_| row.over).and_then(|late| late.why.clone()) {
                        small { class: "late", "{why}" }
                    }
                }
                if let Some(late) = row.late.as_ref() {
                    span { class: if row.over { "ms late" } else { "ms" }, "{late.ms:.1} ms" }
                }
            }
        }
    }
}

#[component]
fn PassCard(project: ReadSignal<ProjectState>, pass: Pass, on_ask: EventHandler<Ask>) -> Element {
    let mut open = use_signal(|| false);
    let id = pass.id.0.0;
    let tracks = match pass.parts.as_slice() {
        [only] => only.name.clone(),
        parts => format!("{} tracks", parts.len()),
    };
    let laned = pass.parts.iter().any(|part| part.lane.is_some());
    // Each press has the pass as it's shown.
    let shown = use_signal(|| pass.clone());
    if *shown.peek() != pass {
        let mut shown = shown;
        shown.set(pass.clone());
    }
    let class = match (pass.verdict, pass.chosen) {
        (Some(Verdict::Discarded), _) => "rv-pass down",
        (_, true) => "rv-pass chosen",
        _ => "rv-pass",
    };
    rsx! {
        div { class, "data-takes-pass": "{pass.number}",
            button { class: "rv-title", "data-takes": "open-{id}", aria_expanded: "{open}", onclick: move |_| open.toggle(),
                b { "Take {pass.number}" }
                span { "{tracks} · from {clock(pass.start)} · {clock(pass.seconds)}" }
                if pass.chosen { em { "In the song" } }
            }
            if pass.gaps > 0 {
                p { class: "rv-gaps", "data-takes-gaps": "{pass.gaps}",
                    if pass.gaps == 1 { "Sound was lost in 1 place: listen before keeping it" }
                    else { "Sound was lost in {pass.gaps} places: listen before keeping it" }
                }
            }
            if pass.recovered {
                div { class: "rv-says",
                    button { "data-takes": "put-back-{id}", onclick: move |_| on_ask.call(press::settle(&project.peek(), &shown.peek(), true)), "Keep it" }
                    button { "data-takes": "take-away-{id}", onclick: move |_| on_ask.call(press::settle(&project.peek(), &shown.peek(), false)), "Take it away" }
                }
            }
            if laned {
                div { class: "rv-says",
                    button { "data-takes": "hear-{id}", aria_pressed: "{pass.auditioned}", onclick: move |_| on_ask.call(press::hear(&shown.peek())),
                        if pass.auditioned { "Hearing it" } else { "Hear" }
                    }
                    button { "data-takes": "choose-{id}", disabled: pass.chosen, onclick: move |_| on_ask.call(press::choose(&shown.peek())), "Use" }
                    for verdict in Verdict::ALL {
                        {
                            let (name, word) = match verdict {
                                Verdict::Kept => ("keep", "Keep"),
                                Verdict::Maybe => ("maybe", "Maybe"),
                                Verdict::Discarded => ("discard", "No"),
                            };
                            rsx! {
                                button { key: "{name}", class: "{name}", "data-takes": "{name}-{id}", aria_pressed: "{pass.verdict == Some(verdict)}",
                                    onclick: move |_| on_ask.call(press::say(&shown.peek(), verdict)),
                                    "{word}"
                                }
                            }
                        }
                    }
                }
            }
            if open() {
                for part in pass.parts.iter() {
                    if let (track, Some(lane)) = (part.track, part.lane) {
                        button { key: "{part.item.0}", class: "rv-part", "data-takes": "part-{part.item.0}", aria_pressed: "{part.chosen}",
                            onclick: move |_| on_ask.call(press::choose_part(track, lane)),
                            span { "{part.name}" }
                            em { if part.chosen { "In the song" } else { "Use here" } }
                        }
                    }
                }
            }
        }
    }
}
