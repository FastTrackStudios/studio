//! Show: the song's light show, following the song or stepped by hand.
//! Where it is, what comes next and when, the big Go and Back, and every
//! cue, a press away.

use dioxus::prelude::*;
use launcher_model::ignition::{Cue, Ignition, IgnitionPress, Mode};
use launcher_view::{I, Icon};

use crate::parts::{Seg, clock};

/// How long before the next cue its count turns, seconds.
const SOON: f64 = 4.0;

/// Where a show is: the cue it's on, the next, and how far to it.
#[derive(Debug, Clone, PartialEq)]
struct Standing {
    on: Option<usize>,
    now: String,
    /// The next cue: its place, its name and (following) the seconds to it.
    next: Option<(usize, String, Option<f64>)>,
    /// How far through the cue it is, 0 to 1 (following).
    through: f32,
}

/// Whether the show goes by the song's time: following it, or left to run
/// on without the lights.
fn by_the_song(ig: &Ignition) -> bool {
    ig.synced && ig.shows.playback
}

impl Standing {
    /// Where `ig` is: by the song's time when it follows (taken over, where
    /// it would be), else by its last GO.
    fn of(ig: &Ignition, at: f64) -> Standing {
        let following = by_the_song(ig);
        let cues = &ig.shows.cues;
        let on = if following { ig.cue_at(at) } else { ig.cue };
        let next = on.map_or(0, |n| n + 1);
        let from = on.and_then(|n| cues.get(n)).map_or(0.0, |cue| cue.at);
        let through = match cues.get(next) {
            Some(cue) if following && cue.at > from => ((at - from) / (cue.at - from)).clamp(0.0, 1.0) as f32,
            _ => 0.0,
        };
        Standing {
            on,
            now: on
                .and_then(|n| cues.get(n))
                .map_or_else(|| "Standing by".to_owned(), |cue| cue.name.clone()),
            next: cues
                .get(next)
                .map(|cue| (next, cue.name.clone(), following.then_some((cue.at - at).max(0.0)))),
            through,
        }
    }
}

/// The count to the next cue: whole seconds, then m:ss from a minute.
fn count(seconds: f64) -> String {
    if seconds >= 60.0 {
        clock(seconds)
    } else {
        format!("{}", seconds.ceil() as i64)
    }
}

/// The page.
#[component]
pub fn ShowPage(ig: ReadSignal<Ignition>, at: ReadSignal<f64>, press: Callback<IgnitionPress>) -> Element {
    let mut picking = use_signal(|| false);
    let shows = use_memo(move || ig.read().shows.clone());
    let mode = use_memo(move || ig.read().mode());
    let loaded = shows.read().loaded.clone();
    let over = use_memo(move || ig.read().taken_over);
    let programmed = loaded.is_some();
    if !programmed && shows.read().names.is_empty() {
        return rsx! { div { class: "gn-empty", "data-ignition-shows": "none", b { "No show" } } };
    }
    rsx! {
        div { class: "gn-show", "data-ignition-mode": mode().name(),
            div { class: "gn-show-head",
                button { class: "gn-show-name", "aria-expanded": "{picking()}", "data-ignition-press": "shows", onclick: move |_| picking.toggle(),
                    b { {loaded.clone().unwrap_or_else(|| "No show".to_owned())} }
                    Icon { name: I::ChevDown, size: 18 }
                }
                if programmed {
                    if over() {
                        button { class: "gn-key on", "data-ignition-press": "resume", onclick: move |_| press.call(IgnitionPress::Resume), "Back to show" }
                    } else {
                        button { class: "gn-key", "data-ignition-press": "take-over", onclick: move |_| press.call(IgnitionPress::TakeOver), "Take over" }
                    }
                }
            }
            if picking() {
                div { class: "gn-show-picker", "data-ignition-picker": "",
                    for name in shows.read().names.clone() {
                        button { key: "{name}", class: if loaded.as_deref() == Some(name.as_str()) && !over() { "gn-line on" } else { "gn-line" }, "data-ignition-show": "{name}",
                            onclick: {
                                let name = name.clone();
                                move |_| {
                                    picking.set(false);
                                    press.call(IgnitionPress::Load(name.clone()));
                                }
                            },
                            b { "{name}" }
                        }
                    }
                    button { class: if programmed && !over() { "gn-line" } else { "gn-line on" }, "data-ignition-show": "",
                        onclick: move |_| {
                            picking.set(false);
                            press.call(IgnitionPress::TakeOver);
                        },
                        b { "No show" }
                    }
                }
            }
            if programmed {
                if shows.read().playback {
                    Seg { mark: "follow", class: "gn-show-seg", options: vec![(true, "Synced".to_owned()), (false, "Cue list".to_owned())], on: ig.read().synced, pick: move |on| press.call(IgnitionPress::Synced(on)) }
                }
                Now { ig, at, press }
                Strip { ig, at }
                Cues { ig, at, press }
                if !over() {
                    Keys { ig, at, press }
                }
            }
        }
    }
}

/// Now and next, as large as the page has room for, read from across a
/// stage.
#[component]
fn Now(ig: ReadSignal<Ignition>, at: ReadSignal<f64>, press: Callback<IgnitionPress>) -> Element {
    let standing = use_memo(move || {
        let mut now = Standing::of(&ig.read(), at());
        // Told a hundredth at a time: nothing drawn is finer.
        now.through = (now.through * 100.0).round() / 100.0;
        now.next = now.next.map(|(n, name, to)| (n, name, to.map(f64::ceil)));
        now
    });
    let now = standing.read();
    let total = ig.read().shows.cues.len();
    let number = now.on.map_or_else(|| "–".to_owned(), |n| (n + 1).to_string());
    let soon = now.next.as_ref().and_then(|(_, _, to)| *to).is_some_and(|to| to <= SOON);
    let next = now.next.clone();
    rsx! {
        div { class: if ig.read().taken_over { "gn-now away" } else { "gn-now" },
            div { class: "gn-now-on", "data-ignition-now": "{now.now}",
                span { class: "gn-now-n", "{number}" i { "/{total}" } }
                b { "{now.now}" }
            }
            div { class: "gn-now-bar", span { style: "width:{now.through * 100.0:.0}%;" } }
            match next {
                Some((n, name, to)) => rsx! {
                    button { class: if soon { "gn-next soon" } else { "gn-next" }, "data-ignition-next": "{n}", onclick: move |_| press.call(IgnitionPress::Cue(n)),
                        span { class: "gn-k", "Next" }
                        b { "{name}" }
                        if let Some(to) = to {
                            em { {count(to)} }
                        }
                    }
                },
                None => rsx! { div { class: "gn-next last", span { class: "gn-k", "Last cue" } } },
            }
        }
    }
}

/// The song's cues end to end, each as long as it lasts: what's played,
/// what's on and what's ahead, at a glance.
#[component]
fn Strip(ig: ReadSignal<Ignition>, at: ReadSignal<f64>) -> Element {
    let blocks = use_memo(move || {
        let cues = ig.read().shows.cues.clone();
        lengths(&cues)
    });
    let on = use_memo(move || Standing::of(&ig.read(), at()).on);
    let head = use_memo(move || {
        let ig = ig.read();
        by_the_song(&ig).then(|| (place(&ig.shows.cues, at()) * 1000.0).round() / 10.0)
    });
    let blocks = blocks.read();
    if blocks.len() < 2 {
        return rsx! {};
    }
    rsx! {
        div { class: "gn-strip-cues", "data-cue-strip": "{blocks.len()}",
            for (n , share) in blocks.iter().enumerate() {
                span { key: "{n}", class: match on() { Some(on) if n == on => "on", Some(on) if n < on => "past", _ => "" }, style: "width:{share * 100.0:.2}%;", i {} }
            }
            if let Some(head) = head() {
                em { style: "left:{head}%;" }
            }
        }
    }
}

/// Where the show's drawn end is: past its last cue by a cue's usual
/// length (a show doesn't say when it ends).
fn end_of(cues: &[Cue]) -> f64 {
    let last = cues.last().map_or(0.0, |cue| cue.at);
    let first = cues.first().map_or(0.0, |cue| cue.at);
    last + ((last - first) / cues.len().saturating_sub(1).max(1) as f64).max(1.0)
}

/// Each cue's share of the show, together 1.
fn lengths(cues: &[Cue]) -> Vec<f64> {
    let Some(first) = cues.first() else { return Vec::new() };
    let end = end_of(cues);
    let whole = end - first.at;
    (0..cues.len())
        .map(|n| (cues.get(n + 1).map_or(end, |next| next.at) - cues[n].at).max(0.0) / whole)
        .collect()
}

/// `at`'s place along the show's cues, 0 to 1.
fn place(cues: &[Cue], at: f64) -> f64 {
    let first = cues.first().map_or(0.0, |cue| cue.at);
    ((at - first) / (end_of(cues) - first).max(1e-6)).clamp(0.0, 1.0)
}

/// How long cue `n` lasts, when another follows it.
fn lasts(cues: &[Cue], n: usize) -> Option<f64> {
    Some(cues.get(n + 1)?.at - cues.get(n)?.at)
}

/// Every cue: those played dimmed, the one on lit; a press goes there.
#[component]
fn Cues(ig: ReadSignal<Ignition>, at: ReadSignal<f64>, press: Callback<IgnitionPress>) -> Element {
    let on = use_memo(move || Standing::of(&ig.read(), at()).on);
    let cues = use_memo(move || ig.read().shows.cues.clone());
    let list: Vec<Cue> = cues();
    let count = list.len();
    let long: Vec<Option<f64>> = (0..count).map(|n| lasts(&list, n)).collect();
    // The cue on is kept in sight, with the ones after it.
    let mut rows = use_signal(Vec::<Option<std::rc::Rc<MountedData>>>::new);
    use_effect(move || {
        let Some(on) = on() else { return };
        let row = rows.peek().get(on.saturating_sub(1)).cloned().flatten();
        if let Some(row) = row {
            spawn(async move {
                let _ = row.scroll_to(ScrollBehavior::Smooth).await;
            });
        }
    });
    rsx! {
        div { class: "gn-cues", "data-ignition-cues": "{count}",
            for (n , cue) in list.into_iter().enumerate() {
                button { key: "{n}", class: if on() == Some(n) { "gn-line on" } else if on().is_some_and(|on| n < on) { "gn-line done-with" } else { "gn-line" }, "data-ignition-cue": "{n}",
                    onmounted: move |event: MountedEvent| {
                        let mut rows = rows.write();
                        if rows.len() <= n {
                            rows.resize(n + 1, None);
                        }
                        rows[n] = Some(event.data());
                    },
                    onclick: move |_| press.call(IgnitionPress::Cue(n)),
                    span { class: "gn-line-n", "{n + 1}" }
                    b { "{cue.name}" }
                    if let Some(long) = long[n] {
                        i { class: "gn-cue-long", {clock(long)} }
                    }
                    i { class: "gn-cue-at", {clock(cue.at)} }
                }
            }
        }
    }
}

/// Back and GO, under the thumbs. Following, they step from the cue the
/// song is in, and the song goes with them.
#[component]
fn Keys(ig: ReadSignal<Ignition>, at: ReadSignal<f64>, press: Callback<IgnitionPress>) -> Element {
    let standing = use_memo(move || {
        let now = Standing::of(&ig.read(), at());
        (now.on, now.next.map(|(n, name, _)| (n, name)))
    });
    let following = use_memo(move || ig.read().mode() == Mode::Synced);
    let (on, next) = standing();
    let after = next.as_ref().map(|(n, _)| *n);
    rsx! {
        div { class: "gn-show-keys",
            button { class: "gn-key undo", title: "Back a cue", "data-ignition-press": "back", disabled: on.is_none(),
                // Blitz presses a disabled button all the same.
                onclick: move |_| match on {
                    None => {}
                    Some(on) if following() => press.call(IgnitionPress::Cue(on.saturating_sub(1))),
                    Some(_) => press.call(IgnitionPress::Back),
                },
                Icon { name: I::SkipBack, size: 24 }
                "Back"
            }
            button { class: if after.is_some() { "gn-key go lit" } else { "gn-key go" }, "data-ignition-press": "go", disabled: after.is_none(),
                onclick: move |_| match after {
                    None => {}
                    Some(n) if following() => press.call(IgnitionPress::Cue(n)),
                    Some(_) => press.call(IgnitionPress::Go),
                },
                b { "GO" }
                span { class: "gn-go-words",
                    span { class: "what", {next.map_or_else(|| "End of the show".to_owned(), |(_, name)| name)} }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use launcher_model::ignition::Shows;

    use super::*;

    fn show(playback: bool) -> Ignition {
        let cues = [("Intro", 0.0), ("Verse", 10.0), ("Chorus", 30.0)];
        Ignition::new(Shows {
            names: vec!["Main".to_owned()],
            loaded: Some("Main".to_owned()),
            cues: cues
                .iter()
                .map(|(name, at)| Cue {
                    name: (*name).to_owned(),
                    at: *at,
                })
                .collect(),
            playback,
        })
    }

    #[test]
    fn a_show_that_follows_counts_down_to_the_next_cue() {
        let standing = Standing::of(&show(true), 25.0);
        assert_eq!((standing.on, standing.now.as_str()), (Some(1), "Verse"));
        assert_eq!(standing.next, Some((2, "Chorus".to_owned(), Some(5.0))));
        assert!((standing.through - 0.75).abs() < 1e-6);
    }

    #[test]
    fn a_show_taken_over_still_says_where_the_song_is() {
        let mut ig = show(true);
        ig.press(IgnitionPress::TakeOver);
        assert_eq!(Standing::of(&ig, 25.0).now, "Verse");
    }

    #[test]
    fn the_strip_is_the_whole_show() {
        let cues = show(true).shows.cues;
        let shares = lengths(&cues);
        assert!((shares.iter().sum::<f64>() - 1.0).abs() < 1e-9);
        assert!(shares[1] > shares[0]);
        assert!((place(&cues, 10.0) - shares[0]).abs() < 1e-9);
        assert_eq!((place(&cues, -5.0), place(&cues, 999.0)), (0.0, 1.0));
        assert!(lengths(&[]).is_empty());
    }

    #[test]
    fn a_cue_list_stands_by_until_its_first_go() {
        let mut ig = show(false);
        let standing = Standing::of(&ig, 25.0);
        assert_eq!(
            (standing.on, standing.next.clone().map(|next| next.0)),
            (None, Some(0)),
            "the song's time doesn't move a cue list"
        );
        ig.press(IgnitionPress::Go);
        assert_eq!(Standing::of(&ig, 25.0).now, "Intro");
    }

    #[test]
    fn the_last_cue_has_no_next() {
        assert_eq!(Standing::of(&show(true), 99.0).next, None);
    }

    #[test]
    fn the_count_reads_at_a_glance() {
        assert_eq!(count(3.2), "4");
        assert_eq!(count(75.0), "1:15");
    }
}
