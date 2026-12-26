//! The arrangement on screen: the whole main area is the shared one
//! (`SongArrangement`) in Signal's tokens, with the shared keys (Space,
//! Enter, `,` `.`, the zoom keys: the shipped profile's), the reference,
//! the sections and markers, then the Patch lane. A click on the Patch lane
//! opens that section's patch menu (its patch, Move, Delete; Add where it
//! has none); anywhere else it places the song there.
//!
//! The cursor: while following, the show's position as the show link
//! carries it (on the song's own timeline, fed every tick and drawn
//! between ticks by the shared cursor); else Signal's own clock, run by
//! Play or Space from where the song is placed, each section's patch
//! played as the cursor reaches it; else where the song was placed.

use std::rc::Rc;
use std::time::Duration;

use dioxus::prelude::*;
use signal_cues::{Cue, CueEdit};
use signal_live_view::tokens::{FILL, FONT, INK, INK_2, INK_3, LIVE, ON_LIVE, RULE, RULE_STRONG, SHEET_2, WELL};
use song_arrangement::{Arrangement, Ask, SongArrangement};
use timeline_lanes::Press;
use web_time::Instant;

use crate::SongRef;
use crate::patches::{self, Gesture, Part};
use crate::timeline::{Frame, song_seconds};

/// The patches' colours, in the order they're offered.
pub const COLOURS: [u32; 8] = [
    0x2F_D6_73, 0x38_BD_F8, 0xFA_C0_53, 0xF4_72_B6, 0xA7_8B_FA, 0xFB_92_3C, 0x2D_D4_BF, 0xE8_79_F9,
];

/// Signal's tokens as the arrangement's colours.
const DRESS: &str = "--sa-ground:#050a06; --sa-ink:#edf1ee; --sa-line:#1d251f; --sa-button:#0e1610; --sa-accent:#2fd673; --sa-on-accent:#051309; --sa-dim:#99a19a;";

/// The arrangement's transport row's height, px: a press's place in the
/// lanes is under it.
const BAR: f64 = 41.0;

/// The Patch lane's place among the arrangement's lanes (the reference is 0).
const PATCH_LANE: usize = 1;

/// How often Signal's own clock moves the cursor on.
const FRAME: Duration = Duration::from_millis(33);

/// Signal's own clock: from `at` seconds (the song's timeline) at `since`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Clock {
    at: f64,
    since: Instant,
}

impl Clock {
    fn now(&self, now: Instant) -> f64 {
        self.at + now.saturating_duration_since(self.since).as_secs_f64()
    }
}

/// Where the cursor is: the followed position (`followed`, the song's
/// timeline), else Signal's own clock at `now`, else where the song was
/// `placed`.
fn cursor(followed: Option<f64>, own: Option<Clock>, placed: f64, now: Instant) -> f64 {
    followed.or_else(|| own.map(|clock| clock.now(now))).unwrap_or(placed)
}

/// The patch menu open: the part pressed, where (the lanes' px).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Menu {
    part: usize,
    x: f64,
    y: f64,
}

/// Song `song`'s arrangement, `cues` (the cue sheet's for it) its Patch
/// lane, `on` the cue playing, the set's entry starting the song at
/// `start` (its timeline's seconds). `followed`: where the followed show is
/// in the song (its timeline), `following` it playing. A click or a key
/// that places the song asks for the cue in force there (`on_cue`, by its
/// place in `cues`); a patch edit is the cue sheet edits that make it
/// (`on_edit`). `patches` are the profile's.
#[component]
pub fn SignalArrangement(
    title: String,
    song: SongRef,
    cues: Vec<Cue>,
    patches: Vec<String>,
    on: Option<usize>,
    followed: ReadSignal<Option<f64>>,
    #[props(default)] following: bool,
    #[props(default)] start: f64,
    on_cue: EventHandler<usize>,
    on_edit: EventHandler<Vec<CueEdit>>,
    /// What plays the song (a show followed, Signal's own player), asked to
    /// play from a place, stop or go somewhere: whether it does.
    #[props(default)]
    on_transport: Option<Callback<(Ask, f64), bool>>,
    /// Why the last edit was refused, when it was.
    #[props(default)]
    trouble: Option<String>,
) -> Element {
    let parts = use_memo(use_reactive!(|song| patches::parts(&song.0.base.sections)));
    let arrangement = use_memo(use_reactive!(|song, cues, patches| {
        let offered = patches::offered(&patches, &cues);
        let colour = |patch: &str| {
            offered
                .iter()
                .position(|each| each.eq_ignore_ascii_case(patch))
                .map(|at| COLOURS[at % COLOURS.len()])
        };
        let lane = patches::lane(&cues, &patches::parts(&song.0.base.sections), &colour);
        let peaks = |source: &str| song.0.peaks.get(source).cloned();
        Rc::new(Arrangement::of(&song.0.base, song.0.markers.clone(), &peaks, vec![lane]))
    }));
    let start_of = move |cues: &[Cue], on: Option<usize>| {
        on.and_then(|cue| cues.get(cue))
            .and_then(|cue| patches::part_of(&parts.peek(), cue))
            .map(|part| parts.peek()[part].start)
    };
    // Where the song rests: the playing cue's section, else the entry's top.
    let mut placed = use_signal(|| start_of(&cues, on).unwrap_or(start));
    let mut own = use_signal(|| None::<Clock>);
    let mut frame = use_signal(Instant::now);
    use_future(move || async move {
        loop {
            futures_timer::Delay::new(FRAME).await;
            if own.peek().is_some() {
                frame.set(Instant::now());
            }
        }
    });
    let position = use_memo(move || cursor(followed(), own(), placed(), frame()));
    // A cue played from outside (the pedal, the sidebar) with nothing
    // running: the song placed at its section.
    use_effect(use_reactive!(|on, cues| {
        if followed.peek().is_some() || own.peek().is_some() {
            return;
        }
        let here = patches::cue_at(&cues, &parts.peek(), *placed.peek());
        if here != on
            && let Some(at) = start_of(&cues, on)
        {
            placed.set(at);
        }
    }));
    // Signal's own clock reaching a section: its patch plays.
    let mut heard = use_signal(|| None::<usize>);
    {
        let cues = cues.clone();
        use_effect(move || {
            let at = position();
            if own.peek().is_none() {
                return;
            }
            let cue = patches::cue_at(&cues, &parts.peek(), at);
            if cue != *heard.peek() {
                heard.set(cue);
                if let Some(cue) = cue {
                    on_cue.call(cue);
                }
            }
        });
    }
    let mut menu = use_signal(|| None::<Menu>);
    let ask = {
        let cues = cues.clone();
        move |ask: Ask| {
            let now = Instant::now();
            let here = *position.peek();
            let ask = match ask {
                Ask::Seek(to) => Ask::Seek(from_top(to, start)),
                ask => ask,
            };
            // Whoever plays the song first; Signal's own clock when nobody
            // does. A show followed is never played over.
            if own.peek().is_none() {
                let taken = on_transport.is_some_and(|on_transport| on_transport.call((ask, here)));
                if taken || followed.peek().is_some() {
                    return;
                }
            }
            match ask {
                Ask::Seek(to) => {
                    placed.set(to);
                    if own.peek().is_some() {
                        own.set(Some(Clock { at: to, since: now }));
                    }
                    if let Some(cue) = patches::cue_at(&cues, &parts.peek(), to) {
                        heard.set(Some(cue));
                        on_cue.call(cue);
                    }
                }
                Ask::Play => own.set(Some(Clock { at: here, since: now })),
                Ask::Pause if own.peek().is_some() => {
                    placed.set(here);
                    own.set(None);
                }
                // No loop or nudge on Signal's own clock.
                _ => {}
            }
        }
    };
    let on_lane = {
        let mut ask = ask.clone();
        move |press: Press| match press.lane {
            Some(PATCH_LANE) => menu.set(patches::part_at(&parts.peek(), press.seconds).map(|part| Menu {
                part,
                x: press.x,
                y: press.y,
            })),
            _ => {
                menu.set(None);
                ask(Ask::Seek(press.seconds));
            }
        }
    };
    let playing = following || own().is_some();
    let offered = patches::offered(&patches, &cues);
    rsx! {
        div { "data-signal-arrangement": "{title}", style: "position:relative; flex:1; min-height:0; height:100%; display:flex; flex-direction:column; padding:8px; box-sizing:border-box; background:{WELL}; font-family:{FONT}; {DRESS}",
            div { style: "position:relative; flex:1; min-height:0; display:flex; flex-direction:column;",
                SongArrangement { arrangement, position, playing, looping: false, loops_and_nudges: false, on_ask: ask, panel: 104.0, keys: true, on_lane }
                if let Some(open) = menu() {
                    PatchMenu {
                        parts: parts(),
                        cues: cues.clone(),
                        offered,
                        open,
                        on_gesture: {
                            let cues = cues.clone();
                            move |gesture: Gesture| {
                                menu.set(None);
                                if let Some(edits) = patches::edits(&cues, &parts.peek(), &gesture) {
                                    on_edit.call(edits);
                                }
                            }
                        },
                        on_close: move |()| menu.set(None),
                    }
                }
            }
            if let Some(trouble) = trouble {
                div { "data-arrangement-trouble": "", style: "position:absolute; right:16px; bottom:14px; padding:6px 10px; border-radius:6px; background:{SHEET_2}; color:#fd7273; font:600 13px {FONT};", "{trouble}" }
            }
        }
    }
}

/// A section's patch menu, where its Patch lane was pressed: its patch
/// change (the patches to pick, Move to the section before or after,
/// Delete), or the patches to add one with.
#[component]
fn PatchMenu(
    parts: Vec<Part>,
    cues: Vec<Cue>,
    offered: Vec<String>,
    open: Menu,
    on_gesture: EventHandler<Gesture>,
    on_close: EventHandler<()>,
) -> Element {
    let part = open.part;
    let name = parts[part].name.clone();
    let here = patches::cue_on(&cues, &parts, part);
    let playing = here.map(|cue| cues[cue].patch.clone());
    let free = |step: isize| {
        part.checked_add_signed(step)
            .filter(|each| *each < parts.len() && patches::cue_on(&cues, &parts, *each).is_none())
    };
    let (before, after) = (free(-1), free(1));
    let (left, top) = ((open.x - 20.0).max(0.0), open.y + BAR + 4.0);
    rsx! {
        div { "data-arrangement-menu": "{name}",
            style: "position:absolute; left:{left}px; top:{top}px; z-index:20; width:300px; max-width:calc(100% - 16px); display:flex; flex-direction:column; gap:8px; padding:10px; border-radius:10px; border:1px solid {RULE_STRONG}; background:{SHEET_2}; box-shadow:0 10px 28px rgba(0,0,0,0.55); font:600 13px {FONT}; color:{INK_2};",
            div { style: "display:flex; align-items:center; gap:8px;",
                b { style: "color:{INK}; font-size:14px;", "{name}" }
                span { style: "color:{INK_3};", if here.is_some() { "plays" } else { "no patch change · add one" } }
                span { style: "flex:1;" }
                button { "data-arrangement-edit": "close", title: "Close", style: "{chip(false)}", onclick: move |_| on_close.call(()), "Close" }
            }
            div { style: "display:flex; flex-wrap:wrap; gap:6px;",
                for (at, patch) in offered.iter().cloned().enumerate() {
                    {
                        let on = playing.as_deref().is_some_and(|playing| playing.eq_ignore_ascii_case(&patch));
                        let colour = COLOURS[at % COLOURS.len()];
                        let chosen = patch.clone();
                        rsx! {
                            button {
                                key: "{patch}",
                                "data-arrangement-patch": "{patch}",
                                "aria-pressed": "{on}",
                                style: "{chip(on)} border-left:4px solid #{colour:06x};",
                                onclick: move |_| on_gesture.call(match here {
                                    Some(cue) => Gesture::Patch { cue, patch: chosen.clone() },
                                    None => Gesture::Add { part, patch: chosen.clone() },
                                }),
                                "{patch}"
                            }
                        }
                    }
                }
            }
            if let Some(cue) = here {
                div { style: "display:flex; gap:6px; border-top:1px solid {RULE}; padding-top:8px;",
                    button { "data-arrangement-edit": "move-back", disabled: before.is_none(), title: "To the section before (one with no change)", style: "{chip(false)}",
                        onclick: move |_| if let Some(part) = before { on_gesture.call(Gesture::Move { cue, part }) },
                        "◀ Move"
                    }
                    button { "data-arrangement-edit": "move-on", disabled: after.is_none(), title: "To the section after (one with no change)", style: "{chip(false)}",
                        onclick: move |_| if let Some(part) = after { on_gesture.call(Gesture::Move { cue, part }) },
                        "Move ▶"
                    }
                    span { style: "flex:1;" }
                    button { "data-arrangement-edit": "delete", title: "Delete this patch change", style: "{chip(false)}", onclick: move |_| on_gesture.call(Gesture::Delete { cue }), "Delete" }
                }
            }
        }
    }
}

/// A chip's look, on (the patch playing here) or not.
fn chip(on: bool) -> String {
    let (ground, ink, line) = if on { (LIVE, ON_LIVE, LIVE) } else { (FILL, INK_2, RULE_STRONG) };
    format!(
        "flex:none; height:30px; padding:0 11px; border-radius:6px; border:1px solid {line}; background:{ground}; color:{ink}; font:700 13px {FONT}; cursor:pointer;"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cursor_is_the_followed_place_else_the_own_clock_else_where_placed() {
        let then = Instant::now();
        let later = then + Duration::from_millis(1_500);
        let clock = Some(Clock { at: 10.0, since: then });
        assert_eq!(cursor(Some(41.3), clock, 2.0, later), 41.3, "followed: the show's place");
        assert!((cursor(None, clock, 2.0, later) - 11.5).abs() < 1e-9, "the own clock runs on");
        assert_eq!(cursor(None, None, 2.0, later), 2.0);
    }
}

/// A seek `to`, Enter's "from the top" the entry's, which starts at `start`.
fn from_top(to: f64, start: f64) -> f64 {
    if to == 0.0 {
        song_seconds(Frame::Entry, start, 0.0)
    } else {
        to.max(0.0)
    }
}
