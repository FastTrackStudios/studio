//! The title strip: Home, a tab for each rig open, and +; and the keys
//! that go between them.

use app_frame::frame::use_strip;
use app_frame::look::{Accent, DIM, Grounds};
use app_frame::tabs::{NewTab, TabFace};
use app_frame::title::{TitleDrag, TitleSpace};
use dioxus::prelude::*;

use crate::open_rigs::{OpenRig, OpenRigs, TabId};

/// Signal's grounds: the family's greys.
pub(crate) const GROUNDS: Grounds = Grounds::SESSION;
const ACCENT: Accent = Accent::SIGNAL;

/// What is asked of the tabs, by a press or a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TabAsk {
    Home,
    Show(TabId),
    Close(TabId),
    /// Heard whatever tab is on, or not.
    Pin(TabId, bool),
    /// The New rig window.
    New,
}

/// The tabs, as the strip draws them.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Strip {
    pub rigs: Signal<OpenRigs>,
    pub on_home: Signal<bool>,
    /// Rigs open here ([`crate::SignalHost::opens_rigs`]); false: the strip
    /// has the one rig's name alone, no Home and no +.
    pub opens: bool,
    /// That one rig's name.
    pub one: Memo<String>,
    pub ask: Callback<TabAsk>,
}

/// A plain key the field, window or tile that has the keyboard answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Enter,
    Escape,
    Rename,
    Delete,
}

impl Answer {
    pub fn of(key: &str) -> Option<Answer> {
        match key {
            "Enter" => Some(Answer::Enter),
            "Escape" => Some(Answer::Escape),
            "F2" => Some(Answer::Rename),
            "Delete" | "Backspace" => Some(Answer::Delete),
            _ => None,
        }
    }
}

/// Who answers the plain keys: the last to come up, by its scope.
#[derive(Clone, Copy)]
pub(crate) struct Answers(pub Signal<Vec<(ScopeId, Callback<Answer>)>>);

impl Answers {
    pub fn hear(self, key: &str) {
        let last = self.0.peek().last().map(|(_, answer)| *answer);
        if let (Some(answer), Some(key)) = (last, Answer::of(key)) {
            answer.call(key);
        }
    }
}

/// `answer` hears the plain keys while this is on screen, unless what came
/// up after it does.
pub(crate) fn use_answers(answer: Callback<Answer>) {
    let answers = use_hook(try_consume_context::<Answers>);
    let me = use_hook(dioxus::core::current_scope_id);
    use_hook(|| {
        if let Some(Answers(mut all)) = answers {
            all.write().push((me, answer));
        }
    });
    use_drop(move || {
        if let Some(Answers(mut all)) = answers {
            all.write().retain(|(scope, _)| *scope != me);
        }
    });
}

/// What a key asks of the tabs: Mod+1 to 8 the tab of that number, Mod+9
/// the last, Mod+0 Home, Ctrl+Tab the next (with Shift, the one before),
/// Mod+W closes the one on, Mod+T is a new rig; as a browser's.
pub(crate) fn asked(key: &str, primary: bool, shift: bool, alt: bool, rigs: &OpenRigs, on_home: bool) -> Option<TabAsk> {
    if !primary || alt {
        return None;
    }
    if key.eq_ignore_ascii_case("tab") {
        // From Home, on to the first tab or back to the last.
        let to = match (on_home, shift) {
            (false, false) => rigs.along(1),
            (false, true) => rigs.along(-1),
            (true, false) => rigs.rigs().first().map(|rig| rig.id),
            (true, true) => rigs.rigs().last().map(|rig| rig.id),
        };
        return to.map(TabAsk::Show);
    }
    if shift {
        return None;
    }
    match key {
        "0" => Some(TabAsk::Home),
        "9" => rigs.rigs().last().map(|rig| TabAsk::Show(rig.id)),
        "t" | "T" => Some(TabAsk::New),
        "w" | "W" if !on_home => rigs.active().map(TabAsk::Close),
        _ => {
            let at = key.parse::<usize>().ok()?.checked_sub(1)?;
            rigs.rigs().get(at).map(|rig| TabAsk::Show(rig.id))
        }
    }
}

/// The shell's keys, but those that are the tabs' ([`asked`]).
pub(crate) struct ShellKeys;

impl app_shell::Keymap for ShellKeys {
    fn command(&self, chord: &app_shell::KeyChord) -> Option<app_shell::Command> {
        let ours = ["k", "w", "t", "tab"].iter().any(|key| chord.key.eq_ignore_ascii_case(key)) || chord.key.parse::<u8>().is_ok();
        if (chord.ctrl || chord.meta) && !chord.alt && ours {
            return None;
        }
        app_shell::DefaultKeymap.command(chord)
    }
}

/// Mounted inside the shell: fills its strip.
#[component]
pub(crate) fn RigTabs(strip: Strip) -> Element {
    use_strip("signal/rigs", move || rsx! { TabStrip { strip } });
    rsx! {}
}

#[component]
fn TabStrip(strip: Strip) -> Element {
    let Strip {
        rigs,
        on_home,
        opens,
        one,
        ask,
    } = strip;
    let home = on_home();
    let rigs = rigs.read().clone();
    rsx! {
        TitleDrag { style: "position:relative; width:100%; height:100%; display:flex; align-items:center; gap:2px; padding:0; min-width:0;",
            if opens {
                TabFace { title: "Home", colour: None, open: home, onpress: move |()| ask.call(TabAsk::Home) }
            } else {
                TabFace { title: one(), colour: None, open: true, onpress: |()| {} }
            }
            // As many as are open: the strip scrolls when they don't fit.
            div { "data-tabs": "", style: "flex:0 1 auto; min-width:0; height:100%; display:flex; align-items:center; gap:2px; overflow-x:scroll; overflow-y:hidden; scrollbar-width:none;",
                for rig in rigs.rigs().iter().cloned() {
                    {
                        let id = rig.id;
                        let on = rigs.active() == Some(id);
                        rsx! {
                            TabFace {
                                key: "{id:?}",
                                title: rig.name.clone(),
                                colour: None,
                                open: on && !home,
                                unsaved: rig.unsaved,
                                mark: rsx! { Heard { rig, on, onpin: move |pinned| ask.call(TabAsk::Pin(id, pinned)) } },
                                onpress: move |()| ask.call(TabAsk::Show(id)),
                                onclose: move |()| ask.call(TabAsk::Close(id)),
                            }
                        }
                    }
                }
            }
            if opens {
                NewTab { title: "New rig", onpress: move |_| ask.call(TabAsk::New) }
            }
            TitleSpace {}
            telemetry_view::SettingsButton {}
            span { style: "flex:none; padding:0 12px; font-size:12px; font-weight:700; letter-spacing:0.04em; color:{ACCENT.ink};", "Signal" }
        }
    }
}

/// A tab's speaker: green while its rig is the one heard, on a green
/// ground while it's pinned. A press pins it, or lets it go.
#[component]
fn Heard(rig: OpenRig, on: bool, onpin: EventHandler<bool>) -> Element {
    let pinned = rig.pinned;
    let (ink, ground) = (
        if on || pinned { ACCENT.ink } else { DIM },
        if pinned { ACCENT.soft } else { "transparent" },
    );
    let title = if pinned {
        "Plays beside the others: press to stop that"
    } else {
        "Keep it playing beside the others"
    };
    rsx! {
        div {
            role: "button",
            "data-tab-pin": "{pinned}",
            aria_label: "{title}",
            aria_pressed: "{pinned}",
            title: "{title}",
            style: "flex:none; width:18px; height:16px; margin-left:-4px; display:flex; align-items:center; justify-content:center; border-radius:4px; background:{ground}; cursor:pointer;",
            // The tab's own press isn't meant.
            onclick: move |event| {
                event.stop_propagation();
                onpin.call(!pinned);
            },
            svg { key: "{ink}", width: "12", height: "12", view_box: "0 0 12 12", style: "width:12px; height:12px;",
                path { d: "M1 4.3h2L6 1.8v8.4L3 7.7H1z", fill: "{ink}" }
                if on || pinned {
                    path { d: "M8 4a3 3 0 0 1 0 4M9.6 2.4a5.2 5.2 0 0 1 0 7.2", fill: "none", stroke: "{ink}", stroke_width: "1.1", stroke_linecap: "round" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn three() -> (OpenRigs, Vec<TabId>) {
        let mut rigs = OpenRigs::default();
        let ids = ["Guitar", "Bass", "Keys"].map(|name| rigs.open(name)).to_vec();
        (rigs, ids)
    }

    #[test]
    fn numbers_go_to_tabs() {
        let (rigs, ids) = three();
        let press = |key: &str| asked(key, true, false, false, &rigs, false);
        assert_eq!(press("1"), Some(TabAsk::Show(ids[0])));
        assert_eq!(press("4"), None, "no fourth tab");
        assert_eq!(press("9"), Some(TabAsk::Show(ids[2])), "the last");
        assert_eq!(press("0"), Some(TabAsk::Home));
        assert_eq!(asked("1", false, false, false, &rigs, false), None, "a plain 1 is typing");
        assert_eq!(asked("1", true, false, true, &rigs, false), None, "the views' keys hold Alt");
    }

    #[test]
    fn tab_goes_round_and_out_of_home() {
        let (rigs, ids) = three();
        assert_eq!(
            asked("Tab", true, false, false, &rigs, false),
            Some(TabAsk::Show(ids[0])),
            "round the end"
        );
        assert_eq!(asked("Tab", true, true, false, &rigs, false), Some(TabAsk::Show(ids[1])));
        assert_eq!(asked("Tab", true, false, false, &rigs, true), Some(TabAsk::Show(ids[0])));
        assert_eq!(asked("Tab", true, true, false, &rigs, true), Some(TabAsk::Show(ids[2])));
    }

    #[test]
    fn w_closes_the_tab_on_and_never_from_home() {
        let (rigs, ids) = three();
        assert_eq!(asked("w", true, false, false, &rigs, false), Some(TabAsk::Close(ids[2])));
        assert_eq!(asked("w", true, false, false, &rigs, true), None);
        assert_eq!(asked("t", true, false, false, &rigs, true), Some(TabAsk::New));
    }

    #[test]
    fn a_plain_key_is_answered_and_typing_isnt() {
        assert_eq!(Answer::of("Enter"), Some(Answer::Enter));
        assert_eq!(Answer::of("F2"), Some(Answer::Rename));
        assert_eq!((Answer::of("a"), Answer::of("Tab")), (None, None));
    }
}
