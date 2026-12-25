//! Keyflow's window: the family's frame in Keyflow's configuration. The
//! strip's tabs are its spaces (Home, Chart); the control bar its
//! transport and the chart's tempo, meter and key; the centre Home or the
//! engraved chart.

use app_frame::bar::{Pill, pill_button};
use app_frame::frame::{Frame, use_strip};
use app_frame::look::{DIM, FAINT, Grounds, INK, RIM};
use app_frame::song::{Asks, NoteValue, Song, SongDisplay};
use app_frame::tabs::{NewTab, TabFace};
use app_frame::title::{TitleDrag, TitleSpace};
use app_frame::transport::{Presses, Shown, TransportPill};
use app_shell::Theme;
use app_shell::ui::{Destination, PrimaryAction};
use chart::ChartAction;
use dioxus::prelude::*;
use notation_view::{EngravedPage, PageState};

use crate::actions::{Action, SpaceId};
use crate::chart::OpenChart;
use crate::home::PhoneHome;
use crate::navigation::{self, Tab};
use crate::parts::{self, ACCENT, ACCENT_TEXT, ON_ACCENT};
use crate::phone::{PhoneColumn, PhoneTop, Playing};
use crate::state::{Entry, Keyflow, Problems};
use crate::theory::shown;

/// Keyflow's window.
///
/// - `library`: the charts Home offers.
/// - `open`: the chart to open on (else the library's first; none: Home).
/// - `saved`: told the chart each time it changes (the app writes it).
/// - `player`: what plays the chart (the app's piano); none: silent.
#[component]
pub fn KeyflowWindow(
    title: String,
    library: Vec<Entry>,
    open: Option<Entry>,
    saved: Option<EventHandler<OpenChart>>,
    #[props(default)] player: Option<crate::playback::Player>,
    /// Makes each chart's shared document as it's opened; none: charts
    /// edited here alone, with no undo.
    #[props(default)]
    opener: Option<crate::state::Opener>,
    /// The window's size as the platform first knows it, logical px (a
    /// browser's inner size): what it's arranged by until it's measured.
    #[props(default)]
    size: Option<(f64, f64)>,
    /// What the app supplies besides the charts: how a listed song is read,
    /// where a new chart goes, what Home says of the library.
    #[props(default)]
    supply: Option<crate::supply::Supply>,
    /// Told the window's state once, as it opens: what an agent's commands
    /// run on ([`Keyflow::command`]).
    ready: Option<EventHandler<Keyflow>>,
) -> Element {
    let keyflow = use_hook(|| Keyflow::new(library.clone(), open.clone(), saved, player.clone(), opener.clone(), supply.clone()));
    crate::keyboard_in::use_keyboard(keyflow);
    crate::setlists::use_arriving(keyflow);
    // The shared document, read at the screen's pace: someone else's edit
    // (or the song arriving) followed, who's here heard, a typing burst
    // ended by a pause.
    use_future(move || async move {
        loop {
            futures_timer::Delay::new(std::time::Duration::from_millis(50)).await;
            keyflow.settle_typed();
            keyflow.settle_heard();
            keyflow.follow_arrived();
            keyflow.follow_parked();
            keyflow.hear_others();
            keyflow.pause_typing();
            keyflow.say_pointer();
        }
    });
    // Each key typed starts its pause; the loop above only catches a run of
    // keys that has none.
    use_effect(move || {
        if keyflow.typed.read().is_some() {
            spawn(async move {
                futures_timer::Delay::new(crate::state::typing_pause(notation_view::engraving::last_took())).await;
                keyflow.settle_typed();
            });
        }
    });
    // With no page to have the keyboard (Home, the setlists), the window has it: what had
    // it is gone with the page, or with the field just closed.
    let mut frame = use_signal(|| None::<std::rc::Rc<MountedData>>);
    use_effect(move || {
        let _asked = keyflow.keys_asked.read();
        let field = keyflow.naming.read().is_some() || *keyflow.transposing.read();
        if keyflow.space() != SpaceId::Chart
            && !field
            && let Some(frame) = frame.read().clone()
        {
            spawn(async move {
                // One that can't take it leaves the keys where they are.
                let _ = frame.set_focus(true).await;
            });
        }
    });
    // Where we are (the page's selection, the text's caret), said to
    // everyone else on the chart as it changes.
    use_effect(move || {
        let _selected = keyflow.page.read().selected;
        let _caret = keyflow.editor.read().selection.primary();
        keyflow.say_where();
    });
    // The person's own marks on it, read as it's shown.
    let shown = use_memo(move || keyflow.chart.read().from.clone());
    use_effect(move || keyflow.show_marks(&shown.read()));
    // And what was typed in it before that its song couldn't take.
    use_effect(move || {
        let _shown = shown.read();
        keyflow.take_up_unread();
    });
    // The player hears the chart as it is, once an edit's page is drawn.
    use_effect(move || {
        let _changed = keyflow.chart.read();
        keyflow.heard_later();
    });
    // The playhead, read at the screen's pace while playing; and, as it
    // changes, why something isn't heard (the piano still loading, a
    // recording that can't be read): in the note the status line shows,
    // taking back only what the player itself said.
    use_future(move || async move {
        let mut said: Option<String> = None;
        let mut playing = false;
        let mut joined = crate::live::HeardAt::default();
        loop {
            futures_timer::Delay::new(std::time::Duration::from_millis(33)).await;
            if keyflow.follow_joined(&mut joined) {
                continue;
            }
            let Some(player) = keyflow.player.peek().clone() else { continue };
            let mut playhead = keyflow.playhead;
            let mut note = keyflow.note;
            if *playhead.peek() < 0.0 {
                keyflow.play_run_on();
                if said.is_some() && *note.peek() == said {
                    note.set(None);
                }
                said = None;
                playing = false;
                continue;
            }
            if !playing {
                // The press said it first (`Keyflow::play`): the player's words, to take back.
                said = note.peek().clone();
                playing = true;
            }
            let now = player.0.silent();
            if now != said {
                if note.peek().is_none() || *note.peek() == said {
                    note.set(now.clone());
                }
                said = now;
            }
            match player.0.position() {
                Some(at) => {
                    playhead.set(at);
                    if !keyflow.runs_on(at) {
                        keyflow.stop_at_the_end(at);
                    }
                }
                // Stopped by itself (the end, the device): where it stopped is
                // kept, and why is still said.
                None => {
                    if let Some(why) = player.0.silent() {
                        note.set(Some(why));
                        said = None;
                    }
                    let mut resume = keyflow.resume;
                    resume.set(*playhead.peek());
                    playhead.set(-1.0);
                }
            }
        }
    });
    use_context_provider(|| keyflow);
    use_context_provider(|| theme::current::CurrentLook(Signal::new(crate::look::keyflow())));
    // What doesn't read, worked out once a change for the Text panel and the status line both.
    let problems = use_memo(move || keyflow.chart.read().problems());
    use_context_provider(|| Problems(problems));
    // How big the window is, as it's laid out and as it changes (a phone
    // turned, a window resized): what it's arranged by, never the platform.
    // A phone opens on Home, unless it was handed a chart to open on: its
    // size is known at once in a browser (before anything is drawn), else
    // when it's first measured.
    let hands_a_chart = open.is_some();
    use_hook(move || {
        let mut viewport = keyflow.viewport;
        viewport.set(size);
        if !hands_a_chart && keyflow.phone() {
            let mut keyflow = keyflow;
            keyflow.go(SpaceId::Home);
        }
    });
    let mut started = use_signal(|| false);
    use_effect(move || {
        let measured = keyflow.viewport.read().is_some();
        if measured && !*started.peek() {
            started.set(true);
            if !hands_a_chart && keyflow.phone() {
                let mut keyflow = keyflow;
                keyflow.go(SpaceId::Home);
            }
        }
    });
    crate::tabs::use_chart_after_reload(keyflow);
    // Asked to open on a new chart: once it's known whether this is a phone,
    // which has gone Home by then, and the chart of before a reload is back.
    let mut open_first = use_signal(|| keyflow.supply.peek().as_ref().is_some_and(|supply| supply.open_first));
    let mut new_first = use_signal(|| keyflow.supply.peek().as_ref().is_some_and(|supply| supply.new_first));
    use_effect(move || {
        let measured = keyflow.viewport.read().is_some();
        if measured && *open_first.peek() {
            open_first.set(false);
            let first = keyflow.library.peek().first().cloned();
            if let Some(first) = first {
                keyflow.open(&first);
            }
        }
        if measured && *new_first.peek() {
            new_first.set(false);
            keyflow.run(Action::NewChart);
        }
    });
    use_hook(move || {
        if let Some(ready) = ready {
            ready.call(keyflow);
        }
    });
    let layout = keyflow.shown_layout();
    let space = keyflow.space();
    let phone = keyflow.phone();
    let words_room = use_memo(move || keyflow.words_room());
    // Playing, as the foot's transport needs it: told when it starts and
    // stops, not at every tick of the playhead.
    let playing = use_memo(move || (keyflow.playhead)() >= 0.0);
    // A phone's chart alone has its own progress and transport ([`PhoneColumn`]), and nothing of the shell's.
    let only = keyflow.chart_only();
    // Edited by finger, its own bar is at the foot.
    let editing = keyflow.touch_pane().is_some();
    use_keyboard_kept(keyflow, editing);
    // Over the pill: the playing, else the set's next and previous song. The
    // bar over a phone's chart says it already, and the keys stay where they are.
    let accessory = if playing() && !keyflow.chart_top() {
        Some(rsx! { Playing {} })
    } else {
        (space == SpaceId::Chart && keyflow.in_set().is_some())
            .then(|| rsx! { div { style: "padding:4px 8px;", crate::setlists::SetStrip { touch: true } } })
    };
    let foot = (phone && !only && !editing).then(|| Foot::of(keyflow, space, playing()));
    // A phone on its side: clear of the notch beside it.
    let sides = if phone {
        "left:env(safe-area-inset-left, 0px); right:env(safe-area-inset-right, 0px);"
    } else {
        ""
    };
    rsx! {
        div {
            "data-keyflow-window": "{space.id()}",
            "data-arrangement": if phone { "phone" } else { "docked" },
            "data-chart-only": "{only}",
            style: "position:absolute; inset:0; {sides} display:flex; outline:none; background:{Grounds::KEYFLOW.seam}; color:{INK}; font-family:system-ui, sans-serif; font-size:13px;",
            // A press on anything that takes no keys of its own leaves them here.
            tabindex: "0",
            onresize: move |event: ResizeEvent| {
                if let Ok(size) = event.get_content_box_size() {
                    keyflow.measured(size.width, size.height);
                }
            },
            onmounted: move |event: MountedEvent| {
                frame.set(Some(event.data()));
            },
            onkeydown: move |event: KeyboardEvent| {
                if key_down(keyflow, &event) {
                    event.prevent_default();
                    event.stop_propagation();
                }
            },
            style { dangerous_inner_html: CONTROLS }
            Frame { title, phone, grounds: Grounds::KEYFLOW, keymap: use_hook(|| app_shell::ui::KeymapHandle::new(ShellKeys)),
                // The shell takes the form the one rule chose, never its own.
                form: (*keyflow.viewport.read()).map(|(width, height)| crate::arrangement::form_factor(width, height)),
                // The setlists' pages have their own bar.
                phone_top_bar: phone.then(|| if only || editing || space == SpaceId::Setlists { rsx! {} } else { rsx! { PhoneTop {} } }),
                theme: phone.then(phone_theme),
                destinations: foot.as_ref().map(|foot| foot.destinations.clone()).unwrap_or_default(),
                destination: foot.as_ref().map(|foot| foot.lit.id().to_owned()),
                on_destination: phone.then(|| EventHandler::new(move |id: String| {
                    if let Some(tab) = Tab::named(&id) {
                        keyflow.run(tab.action());
                    }
                })),
                action: foot.and_then(|foot| foot.round),
                accessory: accessory.filter(|_| phone && !only),
                inside: rsx! { SpaceTabs {} },
                control_bar: rsx! { ControlBar {} },
                layout,
                registry: parts::registry(),
                over: rsx! { HelpSheet {} },
                if phone {
                    PhoneColumn {
                        match space {
                            SpaceId::Home => rsx! { PhoneHome {} },
                            SpaceId::Setlists => rsx! { crate::setlists::SetlistsPage {} },
                            SpaceId::Chart => rsx! { crate::touch_bar::OverBar { room: words_room(), ChartCentre {} } },
                        }
                    }
                } else {
                    match space {
                        SpaceId::Home => rsx! { Home {} },
                        SpaceId::Setlists => rsx! { crate::setlists::SetlistsPage {} },
                        SpaceId::Chart => rsx! { crate::touch_bar::OverBar { ChartCentre {} } },
                    }
                }
            }
            // Over the frame, not in it: a phone's frame draws nothing over itself.
            crate::naming::NameChart {}
            crate::goto::GoTo {}
            crate::transposing::TransposeTo {}
            crate::paste::Paste {}
            crate::paste::Listens {}
            crate::menu::ChartMenu {}
            crate::turning::TurnList {}
        }
    }
}

/// The shell's theme on a phone, in Keyflow's colours: the shell's own
/// surfaces (its foot, its sheet, its bar) on the desktop's
/// grounds.
fn phone_theme() -> Theme {
    let grounds = Grounds::KEYFLOW;
    Theme::dark()
        .set("--as-bg", grounds.seam)
        .set("--as-surface", grounds.panel)
        .set("--as-raised", grounds.bar)
        .set("--as-border", grounds.rule)
        .set("--as-text", INK)
        .set("--as-muted", DIM)
        .set("--as-accent", ACCENT)
        .set("--as-accent-text", ON_ACCENT)
        .set("--as-accent-soft", "rgba(109, 40, 217, 0.28)")
        .set("--as-selected", "rgba(109, 40, 217, 0.35)")
        .set("--as-topbar-bg", grounds.seam)
        .set("--as-topbar-border", format!("1px solid {}", grounds.rule))
}

/// What a phone's foot is: the pill's tabs, the one lit and the round
/// button ([`navigation`] decides each).
struct Foot {
    destinations: Vec<Destination>,
    lit: Tab,
    round: Option<PrimaryAction>,
}

impl Foot {
    fn of(keyflow: Keyflow, space: SpaceId, playing: bool) -> Foot {
        let has_sound = keyflow.player.read().is_some();
        Foot {
            destinations: Tab::ALL
                .into_iter()
                .map(|tab| Destination::new(tab.id(), tab.label(), tab.icon()))
                .collect(),
            lit: navigation::lit(space, (keyflow.sheet)()),
            round: navigation::round(space, playing, has_sound).map(|round| {
                let action = round.action();
                PrimaryAction::new(action.label(), round.icon(), move |()| keyflow.run(action))
            }),
        }
    }
}

/// The shell's keys in Keyflow: its defaults, but for Mod+K and Mod+1…9,
/// which are the chart's (Ctrl+K retypes the chord in note input, Ctrl+3
/// makes a triplet), and Mod+W and Mod+Tab, which are its open charts'
/// ([`crate::tabs`]). Keyflow has no shell tabs for them to go to, and
/// the shell's search box found nothing in it.
pub(crate) struct ShellKeys;

impl app_shell::Keymap for ShellKeys {
    fn command(&self, chord: &app_shell::KeyChord) -> Option<app_shell::Command> {
        let primary = chord.ctrl || chord.meta;
        let ours = ["k", "w", "tab"].iter().any(|key| chord.key.eq_ignore_ascii_case(key)) || chord.key.parse::<u8>().is_ok();
        if primary && !chord.alt && ours {
            return None;
        }
        app_shell::DefaultKeymap.command(chord)
    }
}

/// A key pressed in the window ([`Keyflow::press`]). True when one ran.
fn key_down(keyflow: Keyflow, event: &KeyboardEvent) -> bool {
    let held = event.modifiers();
    let (pressed, ctrl, alt, shift) = (event.key().to_string(), held.ctrl() || held.meta(), held.alt(), held.shift());
    // Option and a digit is a character of its own on a Mac (`£`): the digit
    // to the chart, the character to the text.
    let name = if *keyflow.text_focused.peek() {
        std::borrow::Cow::Borrowed(pressed.as_str())
    } else {
        notation_view::keys::named(&pressed, &event.code().to_string(), notation_view::keys::Held { shift, ctrl, alt })
    };
    if crate::menu::key_down(keyflow, &name) {
        return true;
    }
    // The list of keys is over the page: Escape closes it, and only that.
    let mut help = keyflow.help;
    if name == "Escape" && *help.peek() {
        help.set(false);
        return true;
    }
    if keyflow.length_key(&event.code().to_string(), notation_view::keys::Held { shift, ctrl, alt }) {
        return true;
    }
    // In a browser the keys it keeps have second ones (`Action::web_key`).
    let ran = (cfg!(target_arch = "wasm32") && keyflow.web_key_down(&event.code().to_string(), ctrl, alt, shift))
        || keyflow.key_down(&name, ctrl, alt, shift);
    tracing::debug!(keyflow.key = %name, keyflow.code = ?event.code(), ctrl, alt, shift, ran, "keyflow: a key");
    ran
}

/// The spaces as the strip's tabs, right of the traffic lights.
#[component]
fn SpaceTabs() -> Element {
    let keyflow: Keyflow = use_context();
    use_strip("keyflow/spaces", move || rsx! { SpaceStrip { keyflow: Same(keyflow) } });
    rsx! {}
}

/// A value compared by nothing: the strip's renders read the signals inside.
#[derive(Clone, Copy)]
struct Same<T>(T);

impl<T> PartialEq for Same<T> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[component]
fn SpaceStrip(keyflow: Same<Keyflow>) -> Element {
    let keyflow = keyflow.0;
    let on = keyflow.space();
    let charts = keyflow.open_tabs();
    let has_sets = keyflow.has_sets();
    rsx! {
        TitleDrag { style: "position:relative; width:100%; height:100%; display:flex; align-items:center; gap:2px; padding:0; min-width:0;",
            TabFace { title: "Home", colour: None, open: on == SpaceId::Home, onpress: move |()| keyflow.run(Action::Space(SpaceId::Home)) }
            if has_sets {
                TabFace { title: "Setlists", colour: None, open: on == SpaceId::Setlists, onpress: move |()| keyflow.run(Action::Space(SpaceId::Setlists)) }
            }
            // As many charts as are open: the strip scrolls when they don't fit.
            div { "data-tabs": "", style: "flex:0 1 auto; min-width:0; height:100%; display:flex; align-items:center; gap:2px; overflow-x:scroll; overflow-y:hidden; scrollbar-width:none;",
                for tab in charts {
                    TabFace {
                        key: "{tab.id:?}",
                        title: tab.title,
                        colour: Some(0x8B_5C_F6),
                        open: tab.current && on == SpaceId::Chart,
                        onpress: move |()| keyflow.show_tab(tab.id),
                        onclose: move |()| keyflow.close_tab(tab.id),
                    }
                }
            }
            NewTab { title: "New chart", onpress: move |_| keyflow.run(Action::NewChart) }
            TitleSpace {}
            if on == SpaceId::Chart {
                crate::setlists::SetStrip {}
            }
            telemetry_view::SettingsButton {}
            span { style: "flex:none; padding:0 12px; font-size:12px; font-weight:700; letter-spacing:0.04em; color:{ACCENT_TEXT};", "Keyflow" }
        }
    }
}

/// Buttons and fields in the window's font (a browser gives them its own).
///
/// What can be pressed, a little lighter under the pointer and darker while
/// it's held: a wash over its own ground, so one lit stays lit. Only where
/// there is a pointer: on a phone a touch would leave it on.
const CONTROLS: &str = "
[data-keyflow-window] :is(button, input, select, textarea) { font-family: inherit; }
@media (pointer: coarse) {
    [data-home] [data-action^=chart] { min-height: 44px; padding: 0 14px !important; font-size: 14px !important; }
    .kf-by-key { display: none; }
}
@media (hover: hover) {
[data-palette]:hover, [data-tool]:hover, [data-title-button]:hover, [data-tab-new]:hover, [data-tab][data-tab-open=false]:hover { box-shadow: inset 0 0 0 99px rgba(255, 255, 255, 0.07); }
[data-menu-row]:hover { background: #6D28D9; }
[data-palette]:active, [data-tool]:active, [data-title-button]:active, [data-tab-new]:active { box-shadow: inset 0 0 0 99px rgba(0, 0, 0, 0.22); }
}
";

/// The control bar, as Session's: the palette's switch at the left, the
/// transport and the chart's tempo, meter and key (the family's display,
/// `app_frame::song`) in the middle, the Text and Inspector switches at
/// the right.
#[component]
fn ControlBar() -> Element {
    let keyflow: Keyflow = use_context();
    // While it plays, here or in the session it's joined to, what's in force there.
    let now = use_memo(move || {
        let page = keyflow.last_page.read();
        match (keyflow.playhead)() {
            at if at >= 0.0 => crate::now::Now::at(&keyflow.chart.read(), &page, at),
            _ => crate::now::Now::opening(&page),
        }
    });
    let page = now();
    let run = move |action: Action| EventHandler::new(move |()| keyflow.run(action));
    // A chart with nothing written yet reads as a new chart would: 4/4.
    let meter = if page.meter.0 == 0 || page.meter.1 == 0 {
        (4, 4)
    } else {
        page.meter
    };
    let song = Song {
        bpm: page.tempo.unwrap_or(120.0),
        // The chart's written tempo is its own: a double click keeps it.
        home_bpm: app_frame::song::home_bpm(page.tempo.unwrap_or(120.0)),
        numerator: meter.0.into(),
        denominator: meter.1.into(),
        key: page.key.as_deref().map(shown).unwrap_or_default(),
        note: NoteValue::counted_in(meter.0.into(), meter.1.into()),
    };
    let layout = keyflow.shown_layout();
    let (palette, text, inspector) = (
        layout.left.shown,
        layout.right.showing() == Some(parts::TEXT),
        layout.right.showing() == Some(parts::INSPECTOR),
    );
    let ink = |on: bool| if on { "#ffffff" } else { INK };
    let palette_glyph = rsx! { rect { x: "2", y: "3", width: "12", height: "10", rx: "1.5", fill: "none", stroke: ink(palette), stroke_width: "1.4" } path { d: "M6 3v10", stroke: ink(palette), stroke_width: "1.4" } };
    let pen_out = (keyflow.pen)().is_some();
    let pen_glyph = rsx! { path { d: "M3 13l.9-3.4L11 2.5l2.5 2.5-7.1 7.1z", fill: "none", stroke: ink(pen_out), stroke_width: "1.4", stroke_linejoin: "round" } };
    let text_glyph =
        rsx! { path { d: "M3 4h10M3 7h8M3 10h10M3 13h6", fill: "none", stroke: ink(text), stroke_width: "1.3", stroke_linecap: "round" } };
    let inspector_glyph = rsx! { circle { cx: "8", cy: "8", r: "5.5", fill: "none", stroke: ink(inspector), stroke_width: "1.4" } path { d: "M8 7.2v4M8 4.8v.2", stroke: ink(inspector), stroke_width: "1.6", stroke_linecap: "round" } };
    let titled = |action: Action| action.tip(&action.label());
    let narrow = keyflow
        .viewport
        .read()
        .is_some_and(|(width, _)| width < crate::arrangement::LANDSCAPE_UNDER);
    rsx! {
        TitleDrag { style: "position:relative; width:100%; height:100%; display:flex; align-items:center; gap:6px; padding:0 8px; box-sizing:border-box; min-width:0;",
            div { style: "flex:1 1 0; display:flex; align-items:center; justify-content:flex-start;",
                Pill {
                    {pill_button("palette", titled(Action::Palette), palette.then_some(ACCENT), palette_glyph, run(Action::Palette))}
                }
            }
            TransportPill {
                shown: Shown { playing: (keyflow.playhead)() >= 0.0, ..Shown::default() },
                presses: Presses { back: run(Action::Stop), play: run(Action::Play), stop: run(Action::Stop), record: None, forward: run(Action::Stop) },
            }
            SongDisplay {
                song,
                asks: Asks {
                    note: None,
                    tempo: EventHandler::new(move |bpm: f64| keyflow.set_header(Some(bpm), None)),
                    meter: EventHandler::new(move |meter: (u16, u16)| keyflow.set_header(None, Some(meter))),
                    key: EventHandler::new(move |key: String| keyflow.set_key(key)),
                    typed: Some(EventHandler::new(move |()| keyflow.page_takes_keys())),
                },
            }
            // With nothing to mix, an upright tablet has the room for its buttons.
            if (keyflow.has_reference)() || !narrow {
                MixPill {}
            }
            crate::practise::PractisePill {}
            Pill {
                {pill_button("annotate", titled(Action::Annotate), pen_out.then_some(ACCENT), pen_glyph, run(Action::Annotate))}
            }
            div { style: "flex:1 1 0; display:flex; align-items:center; justify-content:flex-end; gap:10px;",
                People {}
                Pill {
                    {pill_button("text", titled(Action::TextPanel), text.then_some(ACCENT), text_glyph, run(Action::TextPanel))}
                    {pill_button("inspector", titled(Action::Inspector), inspector.then_some(ACCENT), inspector_glyph, run(Action::Inspector))}
                }
            }
        }
    }
}

/// Who's on the chart: everyone else, a coloured circle with their
/// initials each (their name on hover). What it's joined to is said in
/// the status line.
#[component]
fn People() -> Element {
    let keyflow: Keyflow = use_context();
    let others = keyflow.others.read().clone();
    if others.is_empty() {
        return rsx! {};
    }
    let count = others.len();
    rsx! {
        div { "data-people": "{count}", style: "display:flex; align-items:center; gap:4px;",
            for other in others {
                div {
                    key: "{other.author.person.0}-{other.author.device.0}",
                    "data-someone": "{other.name}",
                    title: "{other.name}",
                    style: "width:24px; height:24px; border-radius:12px; display:flex; align-items:center; justify-content:center; \
                            background:{other.colour(1.0)}; color:#0B0B0F; font:700 10px system-ui, sans-serif;",
                    "{other.initials()}"
                }
            }
        }
    }
}

/// What stands over or beside the page, and how the window is arranged: when
/// any of it changes, what had the keyboard may be gone.
#[derive(Clone, Copy, PartialEq)]
struct Around {
    space: SpaceId,
    arrangement: crate::arrangement::Arrangement,
    sideways: bool,
    only: bool,
    editing: bool,
    sheet: Option<crate::arrangement::Sheet>,
    text: bool,
    help: bool,
    menu: bool,
    /// A field of its own has the keyboard while it's open.
    entry: bool,
    field: bool,
}

/// The keyboard given back to the page when what had it closes, or is laid
/// out anew: nothing tells of an element that went with the focus in it.
fn use_keyboard_kept(keyflow: Keyflow, editing: bool) {
    let around = Around {
        space: keyflow.space(),
        arrangement: keyflow.arrangement(),
        sideways: keyflow.sideways(),
        only: keyflow.chart_only(),
        editing,
        sheet: (keyflow.sheet)(),
        text: keyflow.shown_layout().right.showing() == Some(parts::TEXT),
        help: (keyflow.help)(),
        menu: (keyflow.menu)().is_some(),
        entry: keyflow.text_entry(),
        field: (keyflow.naming)().is_some() || (keyflow.transposing)() || (keyflow.pasting)() || (keyflow.going_to)(),
    };
    let mut was = use_signal(|| around);
    use_effect(use_reactive!(|around| {
        let before = was.replace(around);
        if before == around || around.field {
            return;
        }
        let laid_out_anew = (before.arrangement, before.sideways) != (around.arrangement, around.sideways);
        // The text's entry asks for it itself, and keeps it.
        if around.entry {
            return;
        }
        // The text keeps it while its panel is there.
        if *keyflow.text_focused.peek() && around.text && !laid_out_anew {
            return;
        }
        keyflow.page_takes_keys();
    }));
}

/// The chart engraved and edited on the page; every edit goes through the
/// chart's rule.
#[component]
fn ChartCentre() -> Element {
    let keyflow: Keyflow = use_context();
    // Selected before the page was here to be told (a new chart's first beat,
    // from Home): told once it is.
    let selected_first = use_hook(|| *keyflow.selecting.peek());
    use_effect(move || {
        if let Some(selected) = selected_first {
            let _ = keyflow.keys().select(selected);
        }
    });
    let chart = keyflow.chart.read().clone();
    // The last page that read: a chart typed into a state that doesn't
    // read keeps its last engraving up while the text panel says why.
    let page = keyflow.last_page.read().clone();
    // Shown for someone else's instrument: their text and page, bar for bar
    // the chart's; one that can't be moved shows as written, and says why.
    let moved = use_memo(move || (keyflow.shown_for)().of(&keyflow.chart.read()));
    let shown_for = (keyflow.shown_for)();
    let (text, page, written) = match &*moved.read() {
        Some(Ok((text, page))) => (text.clone(), page.clone(), Some(chart.text.clone())),
        Some(Err(_)) | None => (chart.text.clone(), page, None),
    };
    let drawn = use_memo(move || {
        let left = (keyflow.left_out)();
        match &*moved.read() {
            Some(Ok((text, _))) => left.of(text),
            Some(Err(_)) | None => left.of(&keyflow.chart.read().text),
        }
    });
    let execute_all = use_callback(move |actions: Vec<ChartAction>| {
        if let Some(name) = (keyflow.shown_for)().name() {
            return Err(match &*moved.peek() {
                Some(Err(why)) => why.clone(),
                _ => format!("Shown for {name}: choose As written in Info to edit"),
            });
        }
        let mut refused = None;
        keyflow.change(|chart| refused = chart.apply_all(&actions).err());
        refused.map_or(Ok(()), |why| Err(why.to_string()))
    });
    let execute = use_callback(move |action: ChartAction| execute_all.call(vec![action]));
    let mut told = keyflow.page;
    // The chart as it was when the page was last pressed.
    let mut pressed = use_signal(|| None::<u64>);
    // Where a press began, and whether the text was being typed then.
    let mut down = use_hook(|| CopyValue::new(None));
    let (only, taps) = (keyflow.chart_only(), keyflow.taps_toggle());
    // Stopped, a phone's chart shows where Play starts again, as its progress does.
    let playhead = match (keyflow.playhead)() {
        stopped if stopped < 0.0 && taps && (keyflow.resume)() > 0.0 => (keyflow.resume)(),
        playhead => playhead,
    };
    // What the pointer rests on in the Text panel, outlined on the chart.
    let hint = keyflow.text_hover.read().and_then(|at| {
        let text = keyflow.chart.peek().text.clone();
        let places = crate::link::places(&text)?;
        let hinted = crate::link::selected_at(&places, &page, at);
        (hinted != notation_view::gesture::Selected::Nothing).then_some(hinted)
    });
    // What a finger opened is typed in a field of its own ([`crate::typing_line`]).
    let last_at = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(None)));
    let written_at = use_memo(move || {
        let at = keyflow.written_at(last_at.get());
        last_at.set(at);
        at
    });
    let typed_below = {
        let page = keyflow.page.read();
        page.typing.is_some() && (keyflow.phone() || page.touched)
    };
    rsx! {
        div {
            "data-slot-centre": "chart",
            style: "position:absolute; inset:0; display:flex; background:#0D0E10;",
            onpointerdown: move |event| {
                pressed.set(Some(keyflow.chart.peek().revision));
                down.set(Some((event.client_coordinates(), *keyflow.text_focused.peek())));
            },
            // Pressed, or scrolled while the text was typed: a phone's text
            // has the keyboard again. A finger's press sends no click.
            onpointerup: move |event| {
                let Some((from, typed)) = down.take() else { return };
                let pressed = (event.client_coordinates() - from).length() < 10.0;
                if keyflow.text_entry() && (pressed || typed) {
                    let mut presses = keyflow.text_pressed;
                    *presses.write() += 1;
                }
            },
            // Chosen by hand, a place is that place: no longer the one after the chord just written.
            onclick: move |_| {
                let mut touch = keyflow.touch;
                if touch.peek().wrote.is_some() {
                    touch.write().wrote = None;
                }
            },
            EngravedPage {
                width: keyflow.chart_room(),
                text,
                page,
                written,
                drawn: drawn(),
                execute,
                execute_all,
                revision: chart.revision,
                song: shown_for.titled(&chart.title),
                // A phone's top bar names the song already: its line says how the changes are kept.
                line: keyflow.phone().then(|| crate::notes::phone_line(&keyflow.saving.read()).to_owned()),
                playhead,
                paged: keyflow.page_height(),
                whole_pages: only,
                unbroken: keyflow.touch_pane().is_some(),
                // The window's status bar says it all: a strip over the page
                // only to name the part the chart is shown for.
                quiet: only || (keyflow.phone() && keyflow.touch_pane().is_some()) || (!keyflow.phone() && shown_for.titled(&chart.title) == chart.title),
                ontap: taps.then(|| EventHandler::new(move |()| keyflow.run(Action::ChartOnly))),
                onseek: move |seconds: f64| keyflow.seek(seconds),
                snippet: chart.snippet,
                keys: Some(keyflow.keys()),
                // A field over the page has the keyboard; the page takes it back when that closes.
                keyboard: (keyflow.naming)().is_none() && !(keyflow.transposing)() && !typed_below && !keyflow.text_entry(),
                keyboard_asked: (keyflow.keys_asked)(),
                hint,
                annotations: keyflow.marking.read().marks.clone(),
                pen: keyflow.annotating(),
                onannotate: move |action: annotations::AnnotationAction| keyflow.annotate(action),
                onstrike: move |struck: notation_view::heard::Struck| keyflow.strike(&struck),
                onpoint: move |at: Option<(u32, f64, f64)>| keyflow.point(at),
                extending: (keyflow.touch)().extends,
                onopening: (!only && !chart.snippet).then(|| EventHandler::new(move |part| keyflow.set_up_at(part))),
                untitled: (!chart.snippet && crate::naming::title_in(&chart.text).is_none()).then(|| crate::naming::UNNAMED.to_owned()),
                onfingers: move |fingers: usize| keyflow.touch_tapped(fingers),
                aim: keyflow.touch_aim(written_at()),
                opened: (keyflow.charts_opened)(),
                onchord: use_callback(move |moved: [(u32, u32); 2]| keyflow.move_chord(moved)),
                onmenu: (!keyflow.phone()).then(|| EventHandler::new(move |at: (f64, f64)| crate::menu::open(keyflow, at))),
                empty: "A new chart: type it in the Text panel, or add its first section from Sections.".to_owned(),
                others: keyflow
                    .others
                    .read()
                    .iter()
                    .map(|other| notation_view::Someone {
                        name: other.name.clone(),
                        colour: other.colour(0.95),
                        hue: other.hue,
                        selected: other.selected(),
                        pointer: other.pointer(),
                    })
                    .collect::<Vec<_>>(),
                onstate: move |mut state: PageState| {
                    keyflow.touch_began(keyflow.page.peek().touched, state.touched);
                    // A selection made here the page hasn't caught up with:
                    // its older word doesn't undo it.
                    let mut selecting = keyflow.selecting;
                    let pending = *selecting.peek();
                    if let Some(made) = pending {
                        if state.selected != made && state.selected == told.peek().selected {
                            // The page's word from before: ours stands.
                            state.selected = made;
                        } else {
                            // Caught up, or something new chosen since.
                            selecting.set(None);
                        }
                    }
                    // Something pressed on the page: the keyboard is the
                    // page's again (the text lets go as it loses focus too).
                    // The page also selects another bar as typing changes the
                    // bars under it, and the keyboard is the text's then.
                    let by_press = *pressed.peek() == Some(keyflow.chart.peek().revision);
                    if told.peek().selected != state.selected && !keyflow.echoed(state.selected) && by_press {
                        let mut typing = keyflow.text_focused;
                        if *typing.peek() {
                            typing.set(false);
                        }
                    }
                    keyflow.page_moved(&told.peek(), &state);
                    if *told.peek() != state {
                        told.set(state);
                    }
                },
            }
            // A phone's chart alone has them over its transport, with what is said there.
            if !only {
                crate::annotate::PenTools {}
            }
        }
    }
}

/// The chart's piano beside the song's own tracks: PIANO mutes it, and the
/// track sets its level, pressed where it should sit (the keys `[` and `]`
/// step it).
#[component]
fn MixPill() -> Element {
    const TRACK: f64 = 64.0;
    let keyflow: Keyflow = use_context();
    let level = f64::from((keyflow.mix)());
    let muted = (keyflow.piano_muted)();
    // On a tablet held upright the bar has no room for it: gone with nothing to mix, else without its word.
    let narrow = keyflow
        .viewport
        .read()
        .is_some_and(|(width, _)| width < crate::arrangement::LANDSCAPE_UNDER);
    if narrow && !(keyflow.has_reference)() {
        return rsx! {};
    }
    let knob = level * TRACK;
    let percent = (level * 100.0).round();
    let title = format!("The piano, {percent}%: press where it sits; [ and ] step it");
    let (ink, fill, mute) = if muted {
        (app_frame::look::FAINT, app_frame::look::RIM, "The piano is muted: hear it again")
    } else {
        (INK, ACCENT, "Mute the piano")
    };
    rsx! {
        div { "data-mix": "{level:.2}", "data-muted": "{muted}", style: "flex:none; display:flex; align-items:center; gap:6px; height:30px; padding:0 10px; border-radius:15px; border:1px solid {app_frame::look::RIM}; background:{app_frame::look::PILL}; font-size:10px; font-weight:700; letter-spacing:0.06em; color:{ink};",
            if !narrow {
                div {
                    "data-mute": "piano",
                    role: "button",
                    title: "{mute}",
                    "aria-label": "{mute}",
                    "aria-pressed": "{muted}",
                    style: "height:28px; display:flex; align-items:center; cursor:pointer; user-select:none; -webkit-user-select:none;",
                    onclick: move |_| keyflow.mute_piano(),
                    "PIANO"
                }
            }
            div {
                title: "{title}",
                style: "position:relative; width:{TRACK}px; height:28px; cursor:pointer;",
                onclick: move |event: MouseEvent| {
                    let at = event.element_coordinates().x;
                    keyflow.set_mix((at / TRACK) as f32);
                },
                div { style: "position:absolute; left:0; right:0; top:13px; height:2px; border-radius:1px; background:{app_frame::look::RIM};" }
                div { style: "position:absolute; left:0; width:{knob}px; top:13px; height:2px; border-radius:1px; background:{fill};" }
                div { style: "position:absolute; left:{knob - 5.0}px; top:9px; width:10px; height:10px; border-radius:5px; background:{fill};" }
            }
        }
    }
}

/// Home: joining a session, then the library's charts.
#[component]
fn Home() -> Element {
    let keyflow: Keyflow = use_context();
    let query = use_signal(String::new);
    let (snippets, library, all) = crate::home::listed(&keyflow.library.read(), &query.read());
    let empty = crate::home::nothing(all, &query.read(), "No charts yet");
    let first = library.first().cloned();
    let alone = keyflow.supply.read().as_ref().is_some_and(|supply| supply.alone);
    let shelf = keyflow.supply.read().as_ref().and_then(|supply| supply.shelf.clone());
    let (library, account) = crate::home::shelved(library, shelf.as_ref());
    let heading = if account.is_some() { "On this device" } else { "Library" };
    rsx! {
        div { "data-home": "", style: "position:absolute; inset:0; overflow-y:scroll; padding:32px 40px; background:#0D0E10; color:{INK};",
            // Files dropped here are Import's.
            ondragover: move |event: DragEvent| crate::import::over(&event),
            ondrop: move |event: DragEvent| crate::import::dropped(keyflow, &event),
            div { style: "max-width:720px; display:flex; flex-direction:column; gap:24px;",
                crate::notes::LibraryNotes {}
                crate::import::ImportReport {}
                if !alone {
                    div { style: "padding:16px; border-radius:10px; border:1px solid {RIM}; background:#1D1E22;",
                        div { style: "font-size:16px; font-weight:700;", "Edit together" }
                        div { style: "margin-top:4px; color:{DIM};",
                            "Open a song Session has open, or a chart open in another Keyflow: you edit the same chart, each with your own undo, and see where everyone is."
                        }
                    }
                }
                div {
                    div { style: "display:flex; align-items:center; margin-bottom:8px;",
                        div { style: "flex:1; font-size:10px; font-weight:700; letter-spacing:0.1em; text-transform:uppercase; color:{FAINT};", "{heading}" }
                        crate::import::ImportButton {}
                        crate::paste::PasteButton {}
                        button {
                            "data-action": "chart.new",
                            style: "padding:4px 10px; border-radius:6px; border:1px solid {RIM}; background:#1D1E22; color:{INK}; font-size:12px; cursor:pointer;",
                            onclick: move |_| keyflow.run(Action::NewChart),
                            "New chart"
                        }
                    }
                    crate::home::Search { query, all, first }
                    if library.is_empty() {
                        div { style: "color:{DIM};", "{empty}" }
                    }
                    for (n, entry) in library.into_iter().enumerate() {
                        LibraryRow { key: "{n}", entry }
                    }
                }
                if let Some((name, songs)) = account {
                    div { "data-library-account": "",
                        div { style: "font-size:10px; font-weight:700; letter-spacing:0.1em; text-transform:uppercase; color:{FAINT}; margin-bottom:8px;", "{name}" }
                        if songs.is_empty() {
                            div { style: "color:{DIM};", "{empty}" }
                        }
                        for (n, entry) in songs.into_iter().enumerate() {
                            LibraryRow { key: "{n}", entry }
                        }
                    }
                }
                div {
                    div { style: "font-size:10px; font-weight:700; letter-spacing:0.1em; text-transform:uppercase; color:{FAINT}; margin-bottom:8px;", "Snippets" }
                    if snippets.is_empty() {
                        div { style: "color:{DIM};", "None yet" span { class: "kf-by-key", ": select bars in a chart and press Ctrl+Shift+S to keep them" } }
                    }
                    for (n, entry) in snippets.into_iter().enumerate() {
                        LibraryRow { key: "{n}", entry }
                    }
                }
            }
        }
    }
}

/// One chart or snippet of the library, opened when pressed.
#[component]
fn LibraryRow(entry: Entry) -> Element {
    let keyflow: Keyflow = use_context();
    let kind = if entry.snippet { "snippet" } else { "chart" };
    let beside = use_memo(use_reactive!(|entry| crate::home::beside(&entry, !cfg!(target_os = "ios"))));
    let opens = entry.clone();
    rsx! {
        div {
            "data-library-chart": "{entry.title}",
            "data-library-kind": "{kind}",
            style: "display:flex; align-items:baseline; gap:12px; padding:10px 12px; border-radius:8px; cursor:pointer; border-bottom:1px solid {RIM};",
            onclick: move |_| keyflow.open(&opens),
            span { style: "font-size:14px; font-weight:600;", "{entry.title}" }
            span { style: "flex:1 1 0; min-width:0; color:{FAINT}; font-size:11px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;", "{beside}" }
            crate::home::BringButton { entry: entry.clone() }
        }
    }
}

/// The keys the page reads while notes are entered or one is selected, as
/// MuseScore has them: each line's keys, then what they do. The rest are
/// [`Action`]s, with keys of their own.
pub(crate) const NOTE_KEYS: [(&str, &str); 42] = [
    ("N", "Note input: a letter is a note"),
    ("M", "Pitch first: a digit writes the note"),
    ("Shift+M", "Duration mode: 1 – 7 are the key's notes"),
    ("Shift+1 – 7", "There, the length: 64th to whole"),
    ("A – G", "The note (H is B)"),
    ("Shift+A – G", "Added to the chord"),
    ("Ctrl+Shift+A – G", "Insert the note: the later ones move"),
    ("1 – 7", "64th to whole"),
    ("0", "Rest"),
    (".", "Dotted"),
    ("Ctrl+2 – 9", "Tuplet: that many notes in one's time"),
    ("Q / W", "Next value shorter / longer"),
    ("Shift+Q / Shift+W", "Shorter / longer by a dot"),
    ("Alt+W", "Extend to the next note"),
    ("/", "Notes to slashes and back"),
    ("T", "Tie"),
    ("S", "Slur over the notes selected"),
    ("X", "Flip the stem"),
    ("Shift+R", "Repeat the note"),
    ("- / = / +", "Flat, natural, sharp"),
    ("J", "Respell: F♯ or G♭"),
    ("↑ / ↓", "Semitone up / down"),
    ("Ctrl+↑ / Ctrl+↓", "Octave up / down"),
    ("Alt+Shift+↑ / ↓", "Step up / down in the key"),
    ("Alt+1 – 9, 0", "Add the interval above (0: tenth)"),
    ("Alt+Shift+2 – 9, 0", "Add the interval below"),
    ("Ctrl+Alt+1 – 4", "Voice (notes selected: moved to it)"),
    ("Ctrl+Shift+I", "Re-pitch: letters keep the rhythm"),
    // A browser closes its window on Ctrl+Shift+W: not offered there.
    if cfg!(target_arch = "wasm32") {
        ("Ctrl+Shift+Q", "Paste at half the length")
    } else {
        ("Ctrl+Shift+Q / W", "Paste at half / double the length")
    },
    ("Ctrl+Shift+X", "Swap with what was copied"),
    ("Drag sideways", "Move the notes (Ctrl: copy them)"),
    ("← / →", "Back / on"),
    ("Ctrl+← / Ctrl+→", "Bar back / on"),
    ("Shift+← / Shift+→", "Extend the selection"),
    ("Ctrl+Shift+← / →", "Extend it by a bar"),
    ("Ctrl+Shift+Home / End", "Extend it to the start / end"),
    ("Ctrl+A", "Select the whole chart"),
    ("Ctrl+Alt+A", "Select all of the chord"),
    ("Ctrl+Home / Ctrl+End", "First / last bar"),
    ("Delete", "Take the note out"),
    ("Insert", "Insert a bar"),
    ("Escape", "Out of note input"),
];

const HELP_HEADING: &str =
    "grid-column:1 / -1; padding:12px 0 4px; font-size:11px; font-weight:700; letter-spacing:0.08em; text-transform:uppercase;";

/// A line of the `?` sheet.
#[component]
fn HelpLine(does: String, keys: String) -> Element {
    rsx! {
        div { style: "display:flex; justify-content:space-between; gap:8px; padding:3px 0; font-size:12px; border-bottom:1px solid {RIM};",
            span { "{does}" }
            span { style: "flex:none; color:{ACCENT_TEXT}; font-family:ui-monospace, monospace;", "{keys}" }
        }
    }
}

/// `?`: every action and its key.
#[component]
fn HelpSheet() -> Element {
    let keyflow: Keyflow = use_context();
    if !(keyflow.help)() {
        return rsx! {};
    }
    let mut help = keyflow.help;
    rsx! {
        div {
            "data-help": "",
            style: "position:absolute; inset:0; z-index:50; display:flex; align-items:center; justify-content:center; background:rgba(0,0,0,0.55);",
            onclick: move |_| help.set(false),
            div { style: "width:640px; max-height:80%; overflow-y:scroll; padding:18px; border-radius:12px; background:#1D1E22; border:1px solid {RIM}; color:{INK}; \
                          display:grid; grid-template-columns:1fr 1fr; column-gap:24px; row-gap:2px;",
                if cfg!(target_arch = "wasm32") {
                    div { "data-help-browser": "", style: "grid-column:1 / -1; padding:2px 0 8px; font-size:12px; color:{DIM}; border-bottom:1px solid {RIM};",
                        "In a browser, Ctrl or ⌘ with T, N or W (and with Shift) belong to the browser and can't be taken. Keyflow's second keys, Alt+Shift with a letter or digit, are the ones shown here."
                    }
                }
                div { style: "{HELP_HEADING}", "Writing notes" }
                for (keys, does) in NOTE_KEYS {
                    HelpLine { key: "{keys}", does, keys }
                }
                div { style: "{HELP_HEADING}", "Everything else" }
                // The snippets' numbers are one line: `snippet.1` to `.9`.
                for action in Action::all().into_iter().filter(|action| !matches!(action, Action::InsertSnippet(n) if *n > 1)) {
                    HelpLine { key: "{action.id()}", does: action.label(), keys: action.key_here() }
                }
            }
        }
    }
}
