//! Show Buttons: what a show is run by, each given to a button of whatever
//! controller or pedal is plugged in (the next one pressed is it), and how
//! it's pressed: once, held or twice. The stop and the recording are held
//! unless it's said otherwise, so neither is hit by accident.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use action_call::{Call, Value};
use control_surface::{Guard, SurfaceAction, Surfaces, Target};
use dioxus::prelude::*;
use studio_engine::Engine;
use window_parts::{Button, Tone};

use crate::learn::{forgotten, learned_by};
use crate::screen::Screen;

/// How often the controllers are looked at.
const LOOK: Duration = Duration::from_millis(150);

/// What a show is run by: each one's words, the call it is, and how it's
/// pressed until it's said otherwise.
fn offered() -> Vec<(&'static str, Call, Guard)> {
    let once = |words, name: &str| (words, Call::new(name), Guard::Once);
    vec![
        once("Play the set", "perform.play_setlist"),
        ("Stop", Call::new("perform.stop_setlist"), Guard::HOLD),
        (
            "Stop after this song",
            Call::new("perform.stop_set_at").with("when", Value::Text("end_of_song".into())),
            Guard::Once,
        ),
        once("Next song", "perform.next_song"),
        once("Previous song", "perform.previous_song"),
        once("Next section", "perform.next_section"),
        once("Previous section", "perform.previous_section"),
        once("Repeat this section", "perform.repeat_section"),
        once("Skip the next section", "perform.skip_section"),
        once("Vamp", "perform.vamp_section"),
        once("Go on from the vamp", "perform.release_vamp"),
        once("Cancel what's queued", "perform.cancel_queued"),
        once("Start the pad", "perform.start_pad"),
        once("Stop the pad", "perform.stop_pad"),
        ("Record", Call::new("command.toggle_recording"), Guard::HOLD),
        once("Mark this moment", "show_recording.drop_marker"),
        ("Take the show over", Call::new("standby.take_over"), Guard::HOLD),
    ]
}

/// The ways a button is pressed, in the order they're offered.
const PRESSES: [(&str, Guard); 3] = [("Once", Guard::Once), ("Held", Guard::HOLD), ("Twice", Guard::TWICE)];

/// `guard` in words: a time of its own is said.
fn pressed(guard: Guard) -> String {
    match PRESSES.iter().find(|(_, is)| *is == guard) {
        Some((words, _)) => (*words).to_owned(),
        None => match guard {
            Guard::Once => "Once".to_owned(),
            Guard::Hold { ms } => format!("Held {ms} ms"),
            Guard::Twice { within_ms } => format!("Twice in {within_ms} ms"),
        },
    }
}

/// One of them as a row.
#[derive(Debug, Clone, PartialEq)]
struct Row {
    words: &'static str,
    call: Call,
    /// How it's pressed if nothing else is said.
    usual: Guard,
    /// How the button learned for it is pressed, if there's one.
    guard: Option<Guard>,
    by: Vec<String>,
    waiting: bool,
}

fn rows(surfaces: &Surfaces) -> Vec<Row> {
    let row = |(words, call, usual): (&'static str, Call, Guard)| Row {
        words,
        usual,
        guard: surfaces.learned(&call).next().map(|(_, mapping)| mapping.guard),
        by: learned_by(surfaces, &call),
        waiting: surfaces.learning().is_some_and(|learning| learning.target.call() == Some(&call)),
        call: call.clone(),
    };
    offered().into_iter().map(row).collect()
}

const CHOICE: &str =
    "flex:none; width:96px; padding:0 8px; border:1px solid #2a2c31; border-radius:5px; background:#26282d; color:#e8e9ec; font:inherit;";
/// In a panel too narrow for both, what a row's button does is a line over
/// its controls.
const LINE: &str = "flex:none; flex-wrap:wrap; gap:2px 12px; height:auto; min-height:32px; padding:2px 10px;";
/// The least room for that beside them, px.
const NAMED: u32 = 230;
/// How high what a finger presses is, px.
const FINGER: u32 = 44;
/// Its ground there, which the phone's frame takes from every button.
const TILE: &str = "padding:0 12px; border-radius:6px; background:#26282d;";
const LIT_TILE: &str = "padding:0 12px; border-radius:6px; background:var(--accent); color:var(--accent-ink);";

/// A button's own style, `high` px: a finger's has its ground said again.
fn press(high: u32, lit: bool) -> String {
    let ground = if high < FINGER {
        ""
    } else if lit {
        LIT_TILE
    } else {
        TILE
    };
    format!("height:{high}px; {ground}")
}

const WORDS: &str = "min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;";

#[component]
fn ShowButton(row: Row, guard: Guard, high: u32, ask: Callback<Vec<SurfaceAction>>, onguard: Callback<Guard>) -> Element {
    let at = PRESSES.iter().position(|(_, is)| *is == guard);
    let usual = row.usual;
    let by = if row.waiting {
        "Press a button…".to_owned()
    } else {
        row.by.join(" · ")
    };
    let has = !row.by.is_empty();
    let forget = row.call.clone();
    let screen: Screen = use_context();
    let learn = SurfaceAction::LearnControl {
        surface: None,
        target: Target::Run { call: row.call.clone() },
        guard,
    };
    let waiting = row.waiting;
    rsx! {
        div { class: "fts-w-line", "data-show-button": "{row.call.name}", style: LINE,
            div { style: "flex:1 1 {NAMED}px; min-width:0; display:flex; gap:12px;",
                span { "data-show-words": "{row.call.name}", style: "flex:none; white-space:nowrap;", "{row.words}" }
                span { class: "fts-w-note", title: "{by}", style: "flex:1 1 0; {WORDS}", "{by}" }
            }
            div { style: "flex:none; margin-left:auto; display:flex; align-items:center; gap:12px;",
                components::Dropdown {
                    style: "{CHOICE} height:{high}px;",
                    aria_label: "{row.words}: how it's pressed",
                    shown: pressed(guard),
                    rows: components::choices(PRESSES.map(|(words, _)| words), at),
                    onpick: move |n: usize| if let Some((_, guard)) = PRESSES.get(n) { onguard.call(*guard) },
                    onreset: move |()| onguard.call(usual),
                }
                Button {
                    tone: if waiting { Tone::Main } else { Tone::default() },
                    "data-show-learn": "{row.call.name}",
                    style: press(high, waiting),
                    onpress: move |()| ask.call(vec![if waiting { SurfaceAction::CancelLearn {} } else { learn.clone() }]),
                    if waiting { "Cancel" } else { "Learn" }
                }
                Button {
                    disabled: !has,
                    "data-show-forget": "{row.call.name}",
                    style: press(high, false),
                    onpress: move |()| {
                        let now = screen.platform.hub.as_ref().map(|hub| hub.borrow().engine().control_surfaces());
                        ask.call(now.map_or_else(Vec::new, |now| forgotten(&now, &forget)));
                    },
                    "Clear"
                }
            }
        }
    }
}

/// `on_back` where another page opened it, on a phone or a tablet: its
/// buttons are a finger's size then.
#[component]
pub(crate) fn ShowButtonsHere(on_back: Option<EventHandler<()>>) -> Element {
    let high = if on_back.is_some() { FINGER } else { 28 };
    let screen: Screen = use_context();
    let engine: Option<Arc<Engine>> = screen.platform.hub.as_ref().map(|hub| hub.borrow().engine().clone());
    let read = use_callback(move |()| {
        let surfaces = engine.as_ref().map(|engine| engine.control_surfaces());
        rows(&surfaces.unwrap_or_default())
    });
    let mut now = use_signal(|| read.call(()));
    // How one with no button yet is to be pressed once it has.
    let mut chosen = use_signal(BTreeMap::<String, Guard>::new);
    use_future(move || async move {
        loop {
            futures_timer::Delay::new(LOOK).await;
            let next = read.call(());
            if *now.peek() != next {
                now.set(next);
            }
        }
    });
    let has_engine = screen.platform.hub.is_some();
    let ask = use_callback(move |actions: Vec<SurfaceAction>| {
        let mut refused = screen.refused;
        for action in actions {
            if let Err(why) = screen.run_on_engine(action.into()) {
                refused.set(Some(why.to_string()));
                return;
            }
        }
        now.set(read.call(()));
    });
    rsx! {
        components::DropdownRoom { class: "fts-w-panel", style: "position:relative;", "data-show-buttons": "true",
            div { class: "fts-w-list-head",
                if let Some(back) = on_back {
                    Button { "data-show-buttons-back": "true", style: press(high, false), onpress: move |()| back.call(()), "Back" }
                }
                span { class: "fts-w-list-title", "Show buttons" }
                span { class: "fts-w-list-count", "Learn, then press the button or pedal" }
            }
            div { class: "fts-w-lines",
                if !has_engine {
                    div { class: "fts-w-none", "Buttons are plugged into the computer the show plays on" }
                }
                for row in now() {
                    {
                        let key = row.call.name.clone();
                        let guard = row.guard.or_else(|| chosen.read().get(&key).copied()).unwrap_or(row.usual);
                        let (call, learned) = (row.call.clone(), row.guard.is_some());
                        let set = move |guard| {
                            chosen.write().insert(call.name.clone(), guard);
                            if learned {
                                ask.call(vec![SurfaceAction::SetGuard { call: call.clone(), guard }]);
                            }
                        };
                        rsx! {
                            ShowButton { key: "{key}", row, guard, high, ask, onguard: set }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use control_surface::{Control, ControlKind, Takeover, Wire};

    #[test]
    fn every_button_offered_runs_something_and_only_once() {
        let mut names = std::collections::BTreeSet::new();
        for (words, call, _) in offered() {
            assert!(names.insert(call.name.clone()), "{words}: rows are told apart by it");
            let named = call.name.clone();
            actions::Action::from_value(call.to_value()).unwrap_or_else(|why| panic!("{named}: {why}"));
        }
    }

    /// The stop learned from its row is held, says who has it, and lets go.
    #[test]
    fn a_stop_is_learned_held_and_cleared() {
        let apply = |surfaces: &Surfaces, action| surfaces.apply(&action, &actions::is_action).expect("allowed");
        let pedals = pedals_with_nothing();
        let surfaces = apply(&Surfaces::default(), SurfaceAction::AddSurface { surface: pedals });
        let stop = |surfaces: &Surfaces| rows(surfaces).into_iter().find(|row| row.words == "Stop").expect("a row");
        let row = stop(&surfaces);
        assert_eq!((row.guard, row.usual, row.waiting), (None, Guard::HOLD, false));
        let learn = SurfaceAction::LearnControl {
            surface: None,
            target: Target::Run { call: row.call.clone() },
            guard: row.usual,
        };
        let surfaces = apply(&surfaces, learn);
        assert!(stop(&surfaces).waiting);
        let hear = SurfaceAction::HearControl {
            surface: "pedals".into(),
            control: Control {
                id: "cc1.64".into(),
                kind: ControlKind::Button,
                strip: None,
                takeover: Takeover::Jump,
            },
        };
        let mut surfaces = apply(&surfaces, hear);
        let row = stop(&surfaces);
        assert_eq!(
            (row.guard, row.by.as_slice()),
            (Some(Guard::HOLD), &["Pedals, CC 64".to_owned()][..])
        );
        for action in forgotten(&surfaces, &row.call) {
            surfaces = apply(&surfaces, action);
        }
        assert!(stop(&surfaces).by.is_empty());
    }

    fn pedals_with_nothing() -> control_surface::Surface {
        control_surface::Surface {
            id: "pedals".into(),
            name: "Pedals".into(),
            controls: Vec::new(),
            bank_size: 1,
            bank: 0,
            zone: control_surface::HOME.into(),
            mappings: Vec::new(),
            input: None,
            output: None,
            wire: Wire::Midi,
            flipped: false,
        }
    }

    #[test]
    fn a_guard_says_how_its_pressed() {
        assert_eq!(PRESSES.map(|(_, guard)| pressed(guard)), ["Once", "Held", "Twice"]);
        assert_eq!(pressed(Guard::Hold { ms: 900 }), "Held 900 ms");
    }
}
