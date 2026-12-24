//! Keyflow's window: the family's frame in Keyflow's configuration. The
//! strip's tabs are its spaces (Home, Chart); the control bar its
//! transport and the chart's tempo, meter and key; the centre Home or the
//! engraved chart.

use app_frame::bar::{Pill, pill_button};
use app_frame::frame::{Frame, use_strip};
use app_frame::look::{DIM, FAINT, Grounds, INK, RIM};
use app_frame::song::{Asks, NoteValue, Song, SongDisplay};
use app_frame::tabs::TabFace;
use app_shell::Theme;
use app_shell::ui::{Destination, PrimaryAction};
use app_frame::title::{TitleDrag, TitleSpace};
use app_frame::transport::{Presses, Shown, TransportPill};
use chart::ChartAction;
use dioxus::prelude::*;
use notation_view::{EngravedPage, PageState};

use crate::actions::{Action, SpaceId};
use crate::chart::OpenChart;
use crate::parts::{self, ACCENT};
use crate::home::PhoneHome;
use crate::navigation::{self, Tab};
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
    // The shared document, read at the screen's pace: someone else's edit
    // (or the song arriving) followed, who's here heard, a typing burst
    // ended by a pause.
    use_future(move || async move {
        loop {
            futures_timer::Delay::new(std::time::Duration::from_millis(50)).await;
            keyflow.settle_typed();
            keyflow.settle_heard();
            keyflow.follow_arrived();
            keyflow.hear_others();
            keyflow.pause_typing();
            keyflow.say_pointer();
        }
    });
    // Where we are (the page's selection, the text's caret), said to
    // everyone else on the chart as it changes.
    use_effect(move || {
        let _selected = keyflow.page.read().selected;
        let _caret = keyflow.editor.read().selection.primary();
        keyflow.say_where();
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
        loop {
            futures_timer::Delay::new(std::time::Duration::from_millis(33)).await;
            let Some(player) = keyflow.player.peek().clone() else { continue };
            let mut playhead = keyflow.playhead;
            let mut note = keyflow.note;
            if *playhead.peek() < 0.0 {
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
                Some(at) => playhead.set(at),
                // Stopped by itself (the end): where it stopped is kept.
                None => {
                    let mut resume = keyflow.resume;
                    resume.set(*playhead.peek());
                    playhead.set(-1.0);
                }
            }
        }
    });
    use_context_provider(|| keyflow);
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
    use_hook(move || {
        if let Some(ready) = ready {
            ready.call(keyflow);
        }
    });
    let layout = keyflow.shown_layout();
    let space = keyflow.space();
    let phone = keyflow.phone();
    // Playing, as the foot's transport needs it: told when it starts and
    // stops, not at every tick of the playhead.
    let playing = use_memo(move || (keyflow.playhead)() >= 0.0);
    // A phone's chart alone has its own progress and transport ([`PhoneColumn`]), and nothing of the shell's.
    let only = keyflow.chart_only();
    let foot = (phone && !only).then(|| Foot::of(keyflow, space, playing()));
    // A phone on its side: clear of the notch beside it.
    let sides = if phone { "left:env(safe-area-inset-left, 0px); right:env(safe-area-inset-right, 0px);" } else { "" };
    rsx! {
        div {
            "data-keyflow-window": "{space.id()}",
            "data-arrangement": if phone { "phone" } else { "docked" },
            "data-chart-only": "{only}",
            style: "position:absolute; inset:0; {sides} display:flex; outline:none; background:{Grounds::KEYFLOW.seam}; color:{INK}; font-family:system-ui, sans-serif; font-size:13px;",
            tabindex: "-1",
            onresize: move |event: ResizeEvent| {
                if let Ok(size) = event.get_content_box_size() {
                    keyflow.measured(size.width, size.height);
                }
            },
            onmounted: move |event: MountedEvent| {
                // Measured as it's laid out, and kept so: a resize isn't
                // always told (headless, or as a window manager places it).
                spawn(async move {
                    loop {
                        if let Ok(rect) = event.get_client_rect().await {
                            keyflow.measured(rect.size.width, rect.size.height);
                        }
                        let wait = if keyflow.viewport.peek().is_none() { 50 } else { 500 };
                        futures_timer::Delay::new(std::time::Duration::from_millis(wait)).await;
                    }
                });
            },
            onkeydown: move |event: KeyboardEvent| {
                if key_down(keyflow, &event) {
                    event.prevent_default();
                    event.stop_propagation();
                }
            },
            Frame { title, phone, grounds: Grounds::KEYFLOW, keymap: use_hook(|| app_shell::ui::KeymapHandle::new(ShellKeys)),
                // The shell takes the form the one rule chose, never its own.
                form: (*keyflow.viewport.read()).map(|(width, height)| crate::arrangement::form_factor(width, height)),
                phone_top_bar: phone.then(|| if only { rsx! {} } else { rsx! { PhoneTop {} } }),
                theme: phone.then(phone_theme),
                destinations: foot.as_ref().map(|foot| foot.destinations.clone()).unwrap_or_default(),
                destination: foot.as_ref().map(|foot| foot.lit.id().to_owned()),
                on_destination: phone.then(|| EventHandler::new(move |id: String| {
                    if let Some(tab) = Tab::named(&id) {
                        keyflow.run(tab.action());
                    }
                })),
                action: foot.and_then(|foot| foot.round),
                accessory: playing().then(|| rsx! { Playing {} }).filter(|_| phone && !only),
                inside: rsx! { SpaceTabs {} },
                control_bar: rsx! { ControlBar {} },
                layout,
                registry: parts::registry(),
                over: rsx! { HelpSheet {} },
                if phone {
                    PhoneColumn {
                        match space {
                            SpaceId::Home => rsx! { PhoneHome {} },
                            SpaceId::Chart => rsx! { ChartCentre {} },
                        }
                    }
                } else {
                    match space {
                        SpaceId::Home => rsx! { Home {} },
                        SpaceId::Chart => rsx! { ChartCentre {} },
                    }
                }
            }
            // Over the frame, not in it: a phone's frame draws nothing over itself.
            crate::naming::NameChart {}
        }
    }
}

/// The shell's theme on a phone, in Keyflow's colours: the shell's own
/// surfaces (its foot, its sheet, its bar) tinted toward the magenta the
/// desktop's grounds are.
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
        .set("--as-selected", "rgba(232, 71, 154, 0.22)")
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
            destinations: Tab::ALL.into_iter().map(|tab| Destination::new(tab.id(), tab.label(), tab.icon())).collect(),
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
/// a triplet). Keyflow has no shell tabs for them to go to, and the
/// shell's search box found nothing in it.
pub(crate) struct ShellKeys;

impl app_shell::Keymap for ShellKeys {
    fn command(&self, chord: &app_shell::KeyChord) -> Option<app_shell::Command> {
        let primary = chord.ctrl || chord.meta;
        if primary && !chord.alt && (chord.key.eq_ignore_ascii_case("k") || chord.key.parse::<u8>().is_ok()) {
            return None;
        }
        app_shell::DefaultKeymap.command(chord)
    }
}

/// A key pressed in the window ([`Keyflow::press`]). True when one ran.
fn key_down(keyflow: Keyflow, event: &KeyboardEvent) -> bool {
    let held = event.modifiers();
    let (name, ctrl, alt, shift) = (event.key().to_string(), held.ctrl() || held.meta(), held.alt(), held.shift());
    // In a browser the keys it keeps have second ones (`Action::web_key`).
    let ran = (cfg!(target_arch = "wasm32") && keyflow.web_key_down(&event.code().to_string(), ctrl, alt, shift)) || keyflow.key_down(&name, ctrl, alt, shift);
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
    let chart = keyflow.last_page.read().title.clone();
    rsx! {
        TitleDrag { style: "position:relative; width:100%; height:100%; display:flex; align-items:center; gap:2px; padding:0; min-width:0;",
            TabFace { title: "Home", colour: None, open: on == SpaceId::Home, onpress: move |()| keyflow.run(Action::Space(SpaceId::Home)) }
            TabFace { title: if chart.is_empty() { "Chart".to_owned() } else { chart }, colour: Some(0xE8_47_9A), open: on == SpaceId::Chart, onpress: move |()| keyflow.run(Action::Space(SpaceId::Chart)) }
            TitleSpace {}
            span { style: "flex:none; padding:0 12px; font-size:12px; font-weight:700; letter-spacing:0.04em; color:{ACCENT};", "Keyflow" }
        }
    }
}

/// The control bar, as Session's: the palette's switch at the left, the
/// transport and the chart's tempo, meter and key (the family's display,
/// `app_frame::song`) in the middle, the Text and Inspector switches at
/// the right.
#[component]
fn ControlBar() -> Element {
    let keyflow: Keyflow = use_context();
    let page = keyflow.last_page.read().clone();
    let run = move |action: Action| EventHandler::new(move |()| keyflow.run(action));
    // A chart with nothing written yet reads as a new chart would: 4/4.
    let meter = if page.meter.0 == 0 || page.meter.1 == 0 { (4, 4) } else { page.meter };
    let song = Song {
        bpm: page.tempo.unwrap_or(120.0),
        // The chart's written tempo is its own: a double click keeps it.
        home_bpm: app_frame::song::home_bpm(page.tempo.unwrap_or(120.0)),
        numerator: meter.0.into(),
        denominator: meter.1.into(),
        key: page.key.as_deref().map(shown).unwrap_or_default(),
        note: NoteValue::Quarter,
    };
    let layout = keyflow.shown_layout();
    let (palette, text, inspector) = (
        layout.left.shown,
        layout.right.showing() == Some(parts::TEXT),
        layout.right.showing() == Some(parts::INSPECTOR),
    );
    let ink = |on: bool| if on { "#ffffff" } else { INK };
    let palette_glyph = rsx! { rect { x: "2", y: "3", width: "12", height: "10", rx: "1.5", fill: "none", stroke: ink(palette), stroke_width: "1.4" } path { d: "M6 3v10", stroke: ink(palette), stroke_width: "1.4" } };
    let text_glyph = rsx! { path { d: "M3 4h10M3 7h8M3 10h10M3 13h6", fill: "none", stroke: ink(text), stroke_width: "1.3", stroke_linecap: "round" } };
    let inspector_glyph = rsx! { circle { cx: "8", cy: "8", r: "5.5", fill: "none", stroke: ink(inspector), stroke_width: "1.4" } path { d: "M8 7.2v4M8 4.8v.2", stroke: ink(inspector), stroke_width: "1.6", stroke_linecap: "round" } };
    let titled = |action: Action| format!("{} ({})", action.label(), action.key_here());
    rsx! {
        TitleDrag { style: "position:relative; width:100%; height:100%; display:flex; align-items:center; gap:6px; padding:0 8px; box-sizing:border-box; min-width:0;",
            div { style: "flex:1 1 0; display:flex; align-items:center; justify-content:flex-start; min-width:0;",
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
                },
            }
            MixPill {}
            div { style: "flex:1 1 0; display:flex; align-items:center; justify-content:flex-end; gap:10px; min-width:0;",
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

/// The chart engraved and edited on the page; every edit goes through the
/// chart's rule.
#[component]
fn ChartCentre() -> Element {
    let keyflow: Keyflow = use_context();
    let chart = keyflow.chart.read().clone();
    // The last page that read: a chart typed into a state that doesn't
    // read keeps its last engraving up while the text panel says why.
    let page = keyflow.last_page.read().clone();
    // Shown for someone else's instrument: their text and page, bar for bar
    // the chart's; one that can't be moved shows as written, and says why.
    let moved = use_memo(move || (keyflow.shown_for)().of(&keyflow.chart.read()));
    let shown_for = (keyflow.shown_for)();
    let (text, page) = match &*moved.read() {
        Some(Ok((text, page))) => (text.clone(), page.clone()),
        Some(Err(_)) | None => (chart.text.clone(), page),
    };
    let execute = use_callback(move |action: ChartAction| {
        if let Some(name) = (keyflow.shown_for)().name() {
            return Err(match &*moved.peek() {
                Some(Err(why)) => why.clone(),
                _ => format!("Shown for {name}: choose As written in Info to edit"),
            });
        }
        let mut refused = None;
        keyflow.change(|chart| refused = chart.apply(&action).err());
        refused.map_or(Ok(()), |why| Err(why.to_string()))
    });
    let mut told = keyflow.page;
    let (only, taps) = (keyflow.chart_only(), keyflow.taps_toggle());
    // Stopped, a phone's chart shows where Play starts again, as its progress does.
    let playhead = match (keyflow.playhead)() {
        stopped if stopped < 0.0 && taps && (keyflow.resume)() > 0.0 => (keyflow.resume)(),
        playhead => playhead,
    };
    // What the pointer rests on in the Text panel, outlined on the chart.
    let hint = keyflow.text_hover.read().and_then(|at| {
        let text = keyflow.chart.peek().text.clone();
        let places = chart_document_text::places(&text).ok()?;
        let hinted = crate::link::selected_at(&places, &page, at);
        (hinted != notation_view::gesture::Selected::Nothing).then_some(hinted)
    });
    rsx! {
        div { "data-slot-centre": "chart", style: "position:absolute; inset:0; display:flex; background:#0A0609;",
            EngravedPage {
                width: keyflow.chart_room(),
                text,
                page,
                execute,
                revision: chart.revision,
                song: shown_for.titled(&chart.title),
                // A phone's top bar names the song already: its line says how the changes are kept.
                line: keyflow.phone().then(|| crate::notes::phone_line(&keyflow.saving.read()).to_owned()),
                playhead,
                paged: keyflow.page_height(),
                whole_pages: only,
                quiet: only,
                ontap: taps.then(|| EventHandler::new(move |()| keyflow.run(Action::ChartOnly))),
                onseek: move |seconds: f64| keyflow.seek(seconds),
                snippet: chart.snippet,
                keys: Some(keyflow.keys()),
                keyboard: (keyflow.naming)().is_none(),
                hint,
                onpoint: move |at: Option<(u32, f64, f64)>| keyflow.point(at),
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
                    // Something selected on the page: the keyboard is the
                    // page's again (the text lets go as it loses focus too).
                    if told.peek().selected != state.selected {
                        let mut typing = keyflow.text_focused;
                        if *typing.peek() {
                            typing.set(false);
                        }
                    }
                    if *told.peek() != state {
                        told.set(state);
                    }
                },
            }
        }
    }
}

/// The mix between the piano and the reference recording: a track with
/// the piano at its left and the reference at its right, pressed where it
/// should sit (the keys `[` and `]` step it).
#[component]
fn MixPill() -> Element {
    const TRACK: f64 = 64.0;
    let keyflow: Keyflow = use_context();
    let mix = f64::from((keyflow.mix)());
    let has = (keyflow.has_reference)();
    let knob = (1.0 - mix) * TRACK;
    let title = if has {
        format!("Mix: piano {:.0}%, reference {:.0}% (press where it sits; [ and ] step it)", mix * 100.0, (1.0 - mix) * 100.0)
    } else {
        "No reference recording to mix with: a session's reference track, or the chart's \\media".to_owned()
    };
    let opacity = if has { "1" } else { "0.45" };
    rsx! {
        div { "data-mix": "{mix:.2}", title: "{title}", style: "flex:none; display:flex; align-items:center; gap:6px; height:30px; padding:0 10px; border-radius:15px; border:1px solid {app_frame::look::RIM}; background:{app_frame::look::PILL}; opacity:{opacity}; font-size:10px; font-weight:700; letter-spacing:0.06em; color:{app_frame::look::DIM};",
            span { "PIANO" }
            div {
                style: "position:relative; width:{TRACK}px; height:14px; cursor:pointer;",
                onclick: move |event: MouseEvent| {
                    let at = event.element_coordinates().x;
                    keyflow.set_mix((1.0 - at / TRACK) as f32);
                },
                div { style: "position:absolute; left:0; right:0; top:6px; height:2px; border-radius:1px; background:{app_frame::look::RIM};" }
                div { style: "position:absolute; left:{TRACK / 2.0 - 0.5}px; top:3px; width:1px; height:8px; background:{app_frame::look::FAINT};" }
                div { style: "position:absolute; left:{knob - 5.0}px; top:2px; width:10px; height:10px; border-radius:5px; background:{ACCENT};" }
            }
            span { "REF" }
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
    rsx! {
        div { "data-home": "", style: "position:absolute; inset:0; overflow:auto; padding:32px 40px; background:#0A0609; color:{INK};",
            // Files dropped here are Import's.
            ondragover: move |event: DragEvent| crate::import::over(&event),
            ondrop: move |event: DragEvent| crate::import::dropped(keyflow, &event),
            div { style: "max-width:720px; display:flex; flex-direction:column; gap:24px;",
                crate::notes::LibraryNotes {}
                crate::import::ImportReport {}
                div { style: "padding:16px; border-radius:10px; border:1px solid {RIM}; background:#171016;",
                    div { style: "font-size:16px; font-weight:700;", "Edit together" }
                    div { style: "margin-top:4px; color:{DIM};",
                        "Open a song Session has open, or a chart open in another Keyflow: you edit the same chart, each with your own undo, and see where everyone is."
                    }
                }
                div {
                    div { style: "display:flex; align-items:center; margin-bottom:8px;",
                        div { style: "flex:1; font-size:10px; font-weight:700; letter-spacing:0.1em; text-transform:uppercase; color:{FAINT};", "Library" }
                        crate::import::ImportButton {}
                        button {
                            "data-action": "chart.new",
                            style: "padding:4px 10px; border-radius:6px; border:1px solid {RIM}; background:#171016; color:{INK}; font-size:12px; cursor:pointer;",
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
                div {
                    div { style: "font-size:10px; font-weight:700; letter-spacing:0.1em; text-transform:uppercase; color:{FAINT}; margin-bottom:8px;", "Snippets" }
                    if snippets.is_empty() {
                        div { style: "color:{DIM};", "None yet: select bars in a chart and press Ctrl+Shift+S to keep them" }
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
    rsx! {
        div {
            "data-library-chart": "{entry.title}",
            "data-library-kind": "{kind}",
            style: "display:flex; align-items:baseline; gap:12px; padding:10px 12px; border-radius:8px; cursor:pointer; border-bottom:1px solid {RIM};",
            onclick: move |_| keyflow.open(&entry),
            span { style: "font-size:14px; font-weight:600;", "{entry.title}" }
            span { style: "flex:1 1 0; min-width:0; color:{FAINT}; font-size:11px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;", "{entry.from}" }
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
            div { style: "width:640px; max-height:80%; overflow:auto; padding:18px; border-radius:12px; background:#171016; border:1px solid {RIM}; color:{INK}; \
                          display:grid; grid-template-columns:1fr 1fr; column-gap:24px; row-gap:2px;",
                if cfg!(target_arch = "wasm32") {
                    div { "data-help-browser": "", style: "grid-column:1 / -1; padding:2px 0 8px; font-size:12px; color:{DIM}; border-bottom:1px solid {RIM};",
                        "In a browser, Ctrl or ⌘ with T, N or W (and with Shift) belong to the browser and can't be taken. Keyflow's second keys, Alt+Shift with a letter or digit, are the ones shown here."
                    }
                }
                // The snippets' numbers are one line: `snippet.1` to `.9`.
                for action in Action::all().into_iter().filter(|action| !matches!(action, Action::InsertSnippet(n) if *n > 1)) {
                    div { key: "{action.id()}", style: "display:flex; justify-content:space-between; gap:8px; padding:3px 0; font-size:12px; border-bottom:1px solid {RIM};",
                        span { "{action.label()}" }
                        span { style: "color:{ACCENT}; font-family:ui-monospace, monospace;", "{action.key_here()}" }
                    }
                }
            }
        }
    }
}
