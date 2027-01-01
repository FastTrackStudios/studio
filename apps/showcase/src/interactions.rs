//! The interactions: one short clip per pointer gesture, on the fast path
//! (one arrangement on a fixture, the desk applying its edits by the
//! contracts' rules). Each is a little script run by the same runner as
//! the big ones: real pointer and modifier events through the view, the
//! pointer drawn, the held keys shown.
//!
//! The page lists every gesture the arrangement should have: the clips in
//! `interactions.styx`, the view's own table (`timeline_view_model::GESTURES`)
//! and the mouse map's contexts for the arrangement, so a gesture with no
//! clip, or a clip that fails, is a visible gap.

use std::{cell::RefCell, rc::Rc};

use dioxus::prelude::*;
use facet::Facet;
use headless_window::{Headless, Tree};
use showcase_kit::{
    chrome::{self, Caption, Framed, Look},
    gallery::file_name,
    point::Vocabulary,
    runner::{self, Filming, Outcome, Room, Run, Window},
    script::{Client, Script, Step},
};
use view_fixtures::Desk;
use view_shell::{Bench, Host, Shell, View};

/// The clips, as written.
pub const INTERACTIONS: &str = include_str!("../interactions.styx");

/// One gesture's clip.
#[derive(Debug, Clone, PartialEq, Facet)]
pub struct Interaction {
    pub name: String,
    /// The binding in words, as the page shows it.
    pub binding: String,
    pub seconds: f64,
    /// The fixture it starts from (`song` when left out).
    pub fixture: Option<String>,
    /// The view it's on, when not its set's (a lighting item moved in the
    /// arrangement, among the cue editor's clips).
    pub view: Option<String>,
    pub steps: Vec<Step>,
    /// What must be on screen after, by name; "2 of the item Bass Intro" counts.
    pub expect: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Facet)]
pub struct Interactions {
    pub interactions: Vec<Interaction>,
}

pub fn interactions() -> Interactions {
    facet_styx::from_str(INTERACTIONS).expect("apps/showcase/interactions.styx reads")
}

/// The chart's clips.
pub const CHART_INTERACTIONS: &str = include_str!("../chart-interactions.styx");

/// The lighting's clips.
pub const LIGHTING_INTERACTIONS: &str = include_str!("../lighting-interactions.styx");

/// The signal chain's clips.
pub const SIGNAL_INTERACTIONS: &str = include_str!("../signal-interactions.styx");

/// One view's clips: where they're written, the view they're on, the
/// page's title, and the view's own list of gestures (a gesture with no
/// clip is a gap on the page).
pub struct Set {
    /// The folder under the interactions folder ("" for the arrangement's,
    /// written at its top as they always were).
    pub folder: &'static str,
    pub view: View,
    pub title: &'static str,
    pub file: &'static str,
    text: &'static str,
    pub gestures: &'static [(&'static str, &'static str)],
}

impl Set {
    pub fn interactions(&self) -> Interactions {
        facet_styx::from_str(self.text).unwrap_or_else(|why| panic!("apps/showcase/{} reads: {why}", self.file))
    }

    /// A clip's snapshot's name.
    pub fn snapshot(&self, name: &str) -> String {
        match self.folder {
            "" => format!("interactions/{}", file_name(name)),
            folder => format!("interactions/{folder}-{}", file_name(name)),
        }
    }
}

/// Every view's clips: the arrangement's, then the chart's.
pub const SETS: [Set; 4] = [
    Set {
        folder: "",
        view: View::Arrangement,
        title: "The arrangement",
        file: "interactions.styx",
        text: INTERACTIONS,
        gestures: timeline_view_model::GESTURES,
    },
    Set {
        folder: "chart",
        view: View::Chart,
        title: "The chart",
        file: "chart-interactions.styx",
        text: CHART_INTERACTIONS,
        gestures: notation_view::gesture::GESTURES,
    },
    Set {
        folder: "lighting",
        view: View::CueEditor,
        title: "Lighting",
        file: "lighting-interactions.styx",
        text: LIGHTING_INTERACTIONS,
        gestures: lighting_item_view::GESTURES,
    },
    Set {
        folder: "signal",
        view: View::Signal,
        title: "Signal",
        file: "signal-interactions.styx",
        text: SIGNAL_INTERACTIONS,
        gestures: signal_view::GESTURES,
    },
];

impl Interaction {
    /// The view it's on: its own, else its set's.
    pub fn view_in(&self, set: View) -> View {
        self.view.as_deref().and_then(View::parse).unwrap_or(set)
    }
}

impl Interaction {
    /// As a one-client script in `theme`, on `view`.
    pub fn script(&self, theme: &str, view: View) -> Script {
        Script {
            name: self.name.clone(),
            seconds: self.seconds,
            opens: Some(self.fixture.clone().unwrap_or_else(|| "golden".into())),
            clients: vec![Client::new("You", theme, view.name())],
            steps: self.steps.clone(),
        }
    }
}

thread_local! {
    // layout:allow(static) the clip's clock: the runner's frame, read by the view through `Host::now_ms`
    static NOW_MS: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

fn now_ms() -> f64 {
    NOW_MS.with(std::cell::Cell::get)
}

#[derive(Clone, Default)]
struct Slot(Rc<RefCell<Option<Signal<Caption>>>>);

#[component]
fn Clip() -> Element {
    let look: Look = use_context();
    let slot: Slot = use_context();
    let (w, h): (u32, u32) = use_context();
    let caption = use_context_provider(|| Signal::new(Caption::default()));
    slot.0.borrow_mut().replace(caption);
    // The window's own size, stated: a percentage of a body with no height
    // is nothing, and the frame's body (which clips) was drawn black.
    rsx! {
        style { "html, body {{ margin: 0; padding: 0; width: 100%; height: 100%; }}" }
        div { style: "position:relative; width:{w}px; height:{h}px; overflow:hidden;", Framed { look, Shell {} } }
    }
}

/// One arrangement on a desk, in a showcase frame: a room of one.
pub struct Fast {
    screen: Headless,
    bench: Bench,
    pub desk: Rc<RefCell<Desk>>,
    caption: Signal<Caption>,
    look: Look,
    words: Vocabulary,
    refused: Option<String>,
    view: View,
    /// The window's keymap (the factory's): what a key the view leaves does.
    keys: key_bindings::KeyBindings,
}

impl Fast {
    /// The arrangement on `fixture`.
    pub fn open(fixture: &str, theme: &str, size: (u32, u32)) -> Result<Fast, String> {
        Fast::open_on(View::Arrangement, fixture, theme, size)
    }

    /// `view` on `fixture`, in a showcase frame.
    pub fn open_on(view: View, fixture: &str, theme: &str, size: (u32, u32)) -> Result<Fast, String> {
        NOW_MS.with(|now| now.set(0.0));
        let fixture = view_fixtures::named(fixture).ok_or_else(|| format!("no fixture named {fixture}"))?;
        let look = chrome::look(theme).ok_or_else(|| format!("no theme named {theme}"))?;
        let desk = Rc::new(RefCell::new(Desk::new(fixture)));
        let views = chrome::load(&look, chrome::themes_folder().as_deref())?;
        let host = Host::new(desk.clone(), view, now_ms, view_shell::never)
            .with_look(views)
            .with_peaks(crate::golden_peaks());
        let bench_slot = host.bench.clone();
        let slot = Slot::default();
        let vdom = VirtualDom::new(Clip)
            .with_root_context(host)
            .with_root_context(look)
            .with_root_context(slot.clone())
            .with_root_context(size);
        let mut screen = Headless::new(vdom, size, 0.0);
        // One frame drawn, as the window draws it: the arrangement's canvas
        // learns its size there and tells its view.
        screen.frame_cost(0.0);
        screen.settle(0.0);
        until_the_chart_is_drawn(&mut screen, 0.0)?;
        let bench = bench_slot.borrow().clone().ok_or("the shell didn't make its bench")?;
        let caption = (*slot.0.borrow()).ok_or("the clip didn't make its caption")?;
        let (profile, _) = factory_settings::keymaps::keymap(None);
        let active = Some(profile.name.clone());
        let keys = key_bindings::KeyBindings::from_profiles(vec![profile], active);
        Ok(Fast {
            screen,
            bench,
            desk,
            caption,
            look,
            words: crate::vocabulary(),
            refused: None,
            view,
            keys,
        })
    }

    /// What the window does with a key the view left (Studio's order, its
    /// `Screen::key`): the keymap's binding for `chord` in the view's
    /// context, else the global one; a Studio command worked out from what's
    /// here now (`timeline_view_model::commands`), its edits run as the
    /// view's are. A sequence's later keys aren't followed: no clip presses
    /// one. A binding that's no command is said, on the refusal line.
    fn window_key(&mut self, chord: &str) {
        let Some(chord) = window_chord(chord) else { return };
        let context = if self.view == View::Arrangement {
            key_bindings::Context::Main
        } else {
            key_bindings::Context::Global
        };
        let key_bindings::Lookup::Run(binding) = self.keys.lookup(&context, &key_bindings::Keys(vec![chord])) else {
            return;
        };
        let Some(command) = key_bindings::Command::of_call(&binding.run) else {
            self.refused = Some(format!("{} isn't a command this window runs", binding.run.name));
            return;
        };
        let asked = {
            let desk = self.desk.borrow();
            let (project, timeline, transport) = (desk.project(), desk.timeline(), desk.transport());
            let now = timeline_view_model::commands::Now {
                held: &[],
                held_from: None,
                project,
                timeline,
                playing: transport.playing,
                looping: transport.looping,
                metronome: transport.metronome,
                playhead: desk.playhead(view_fixtures::desk_clock(now_ms())),
                loop_range: timeline.presence.loop_range.map(|range| (range.start, range.end)),
            };
            timeline_view_model::commands::resolve(command, &now)
        };
        let bench = self.bench.clone();
        for asked in asked {
            match asked {
                timeline_view_model::commands::Asked::Edit(edit) => {
                    // Refused: on the window's line, as any edit's refusal.
                    let _ = self.screen.in_runtime(|| bench.run(edit));
                }
                other => self.refused = Some(format!("{other:?} isn't run in a showcase window")),
            }
        }
        self.screen.settle(now_ms());
    }

    /// What the gesture left: the selection, the time selection, and every
    /// item's place, as text (the snapshot a clip is tested against).
    pub fn outcome(&self) -> String {
        let desk = self.desk.borrow();
        let timeline = desk.timeline();
        let mut out = format!(
            "presence: {:?}\nplayhead: {:.3}\n",
            timeline.presence,
            desk.playhead(view_fixtures::desk_clock(now_ms()))
        );
        let mut items: Vec<_> = desk
            .project()
            .items
            .all()
            .iter()
            .map(|item| {
                format!(
                    "item {} on track {}: {:.3} s, {:.3} s long\n",
                    item.id.0, item.track.0, item.position, item.length
                )
            })
            .collect();
        items.sort();
        out.extend(items);
        // Every lighting clip and the show's cues' colours, when there's
        // lighting: what a cue editor's button changed.
        for item in desk.project().items.all().iter().filter(|item| item.kind == lighting_item::KIND) {
            if let Some(editor) = lighting_item_view::model::editor(desk.project(), item.id, 0.0) {
                for clip in &editor.clips {
                    out.push_str(&format!(
                        "lighting clip {} {} on {}: beat {} for {}, level {:.2}, fades {:.2}/{:.2}, speed {:.2}\n",
                        clip.id.0,
                        clip.name,
                        clip.lane_name,
                        clip.start,
                        clip.length,
                        clip.intensity,
                        clip.fade_in,
                        clip.fade_out,
                        clip.speed
                    ));
                }
                for cue in &editor.cues {
                    out.push_str(&format!("cue {} {}\n", cue.name, cue.colour.as_deref().unwrap_or("")));
                }
                for clip in editor.clips.iter().filter(|clip| !clip.effects.is_empty()) {
                    for (_, effect, bars) in &clip.effects {
                        out.push_str(&format!("{} runs {effect} once every {bars} bars\n", clip.name));
                    }
                }
                for name in view_fixtures::lighting::COLOURS {
                    out.push_str(&format!(
                        "palette {name} {}\n",
                        lighting_item_view::model::palette_css(&editor, name).unwrap_or_default()
                    ));
                }
            }
        }
        // Every chain: each lane's blocks in order, on or off, and the
        // values set; the presets the bench keeps.
        for owned in desk.project().effects.chains() {
            for lane in &owned.chain.lanes {
                let form = lane.form.as_deref().unwrap_or("");
                out.push_str(&format!("chain {:?} lane {} {form}:", owned.owner, lane.name));
                for block in &lane.blocks {
                    let off = if block.bypass { " off" } else { "" };
                    let values: Vec<String> = block.params.iter().map(|(key, value)| format!("{key}={value:.3}")).collect();
                    out.push_str(&format!(" [{} {}{off} {}]", block.id, block.kind.processor(), values.join(" ")));
                }
                out.push('\n');
            }
        }
        let presets = self.bench.presets.peek().clone();
        for preset in &presets.blocks {
            out.push_str(&format!("block preset {}\n", preset.name));
        }
        // On the chart, its bars: each bar's chord line (symbol, a push
        // mark, the beat), its key and words; each section.
        let page = if self.view == View::Chart {
            chart_editing::page(desk.project(), chart_editing::UNTITLED)
        } else {
            chart::ChartPage::default()
        };
        for section in &page.sections {
            out.push_str(&format!("section {}\n", section.name));
            for bar in &section.bars {
                let beat = f64::from(bar.beat_ticks().max(1));
                let line: Vec<String> = bar
                    .slots
                    .iter()
                    .filter_map(|slot| {
                        let at = f64::from(slot.at) / beat + 1.0;
                        match &slot.kind {
                            chart::SlotKind::Chord { symbol, pushed } => {
                                Some(format!("{symbol}{}@{at}", "'".repeat(pushed.map_or(0, chart::Push::quotes))))
                            }
                            chart::SlotKind::Rest => Some(format!("r@{at}")),
                            chart::SlotKind::Hold => None,
                        }
                    })
                    .collect();
                let key = bar.key.as_deref().map(|key| format!(" key {key}")).unwrap_or_default();
                let words = bar.lyric.as_deref().map(|words| format!(" \"{words}\"")).unwrap_or_default();
                out.push_str(&format!("  bar {}: {}{key}{words}\n", bar.number, line.join(" ")));
            }
        }
        out
    }
}

impl Room for Fast {
    fn windows(&mut self) -> Vec<&mut dyn Window> {
        vec![self as &mut dyn Window]
    }

    fn advance(&mut self, now: f64) {
        NOW_MS.with(|clock| clock.set(now));
        let bench = self.bench.clone();
        self.screen.in_runtime(|| bench.tick());
        // Each frame shows the chart as its text stands, not the drawing
        // before an edit. One that never comes is left as it is: the clip's
        // expectations then say what isn't on screen.
        if until_the_chart_is_drawn(&mut self.screen, now).is_err() {
            self.screen.settle(now);
        }
    }
}

impl Window for Fast {
    fn tree(&mut self) -> Tree {
        let tree = self.screen.tree();
        // What the arrangement's, the mixer's and the MIDI editor's canvases
        // draw, as anchors.
        [
            self.bench.geometry.borrow().clone(),
            self.bench.mixer_geometry.borrow().clone(),
            self.bench.midi_geometry.borrow().clone(),
        ]
        .into_iter()
        .flatten()
        .fold(tree, |tree, geometry| {
            headless_window::with_anchors(tree, &geometry, self.screen.size())
        })
    }

    fn screen(&mut self) -> &mut Headless {
        &mut self.screen
    }

    fn vocabulary(&self) -> &Vocabulary {
        &self.words
    }

    fn action(&mut self, name: &str, _args: &str, _now: f64) -> Result<(), String> {
        Err(format!("an interaction clip runs no named actions ({name}): gestures only"))
    }

    fn screensets(&self) -> Vec<(String, Option<u8>)> {
        Vec::new()
    }

    fn screenset(&self) -> String {
        self.view.name().into()
    }

    fn caption(&mut self, caption: Caption) {
        let mut signal = self.caption;
        if *signal.peek() != caption {
            self.screen.in_runtime(|| signal.set(caption));
        }
    }

    fn accent(&self) -> [u8; 3] {
        let (r, g, b) = self.look.accent;
        [r, g, b]
    }

    fn state(&self) -> [String; 3] {
        let desk = self.desk.borrow();
        let playhead = desk.playhead(view_fixtures::desk_clock(now_ms()));
        // The view, the presets the bench keeps (a preset saved changes no
        // document: the library is the engine's), and the strip faces the
        // mixer has open ("Controls in the strip" in an insert's list opens one, the mixer's own).
        let open: Vec<String> = self
            .screen
            .tree()
            .elements
            .iter()
            .filter_map(|e| e.attr("data-strip-face").map(str::to_owned))
            .collect();
        // The chart's view state: its tool's marks (selection, caret, what's
        // typed) where they are, and its status line (the input mode).
        let chart: Vec<String> = self
            .screen
            .tree()
            .elements
            .iter()
            .filter_map(|e| {
                e.attr("data-mark")
                    .map(|mark| format!("{mark}@{:?}", e.rect))
                    .or_else(|| e.attr("data-notation-status").map(str::to_owned))
            })
            .collect();
        [
            format!("{:?}", desk.project()),
            format!("{:?}", desk.timeline().presence),
            format!(
                "{:?} {playhead:.3} {:?} {open:?} {chart:?}",
                desk.timeline().view,
                self.bench.presets.peek()
            ),
        ]
    }

    fn take_refusal(&mut self) -> Option<String> {
        let sent = self.desk.borrow_mut().take_sent();
        let refused = sent.into_iter().rev().find_map(|sent| sent.refused.map(|why| format!("{why:?}")));
        refused.or_else(|| self.refused.take())
    }

    /// To the view first; a key it used (anything it changed) stops there,
    /// any other goes on to the window's keymap ([`Fast::window_key`]).
    fn key(&mut self, chord: &str, now_ms: f64) {
        let before = self.state();
        showcase_kit::runner::key(&mut self.screen, chord, now_ms);
        if self.state() == before {
            self.window_key(chord);
        }
    }
}

/// `chord` as a script writes it ("ctrl+shift+z", "s") as the keymap reads
/// it: none for a chord it can't name.
fn window_chord(chord: &str) -> Option<key_bindings::Chord> {
    let parts: Vec<&str> = chord.split('+').collect();
    let (name, mods) = parts.split_last()?;
    let has = |m: &str| mods.iter().any(|held| held.eq_ignore_ascii_case(m));
    let held = key_bindings::Modifiers {
        ctrl: has("ctrl"),
        alt: has("alt"),
        shift: has("shift"),
        meta: has("meta") || has("cmd"),
    };
    key_bindings::Chord::from_key(name, held)
}

/// Where a chart is on screen, frames at `now_ms` until what it shows is
/// drawn of the text it has: its pages are engraved and painted on a thread
/// of their own (`notation-view`'s drawer), so no number of frames is
/// enough, and after an edit the drawing before stays up until the new one
/// comes. No chart on screen: at once. Bounded: a drawing that never comes
/// is an error.
pub(crate) fn until_the_chart_is_drawn(screen: &mut Headless, now_ms: f64) -> Result<(), String> {
    for _ in 0..20_000 {
        screen.settle(now_ms);
        if chart_is_drawn(screen) {
            screen.settle(now_ms);
            return Ok(());
        }
        std::thread::yield_now();
    }
    Err("the chart's drawing never came".into())
}

/// Whether the chart shown, if any, is drawn of its text: no drawing asked
/// for and not back, and its pages and bars placed or its page saying
/// there's no chart.
fn chart_is_drawn(screen: &Headless) -> bool {
    if screen.find("[data-engraved-page]").is_none() {
        return true;
    }
    if screen.find("[data-engraved-drawing=true]").is_some() {
        return false;
    }
    let placed = screen.find("[data-page]").is_some() && screen.find("[data-kind=bar]").is_some();
    placed || !no_chart_text(screen).is_empty()
}

/// The words of a "no chart" page (empty while it's still engraving).
fn no_chart_text(screen: &Headless) -> String {
    screen
        .tree()
        .elements
        .iter()
        .find(|e| e.attr("data-engraved-page-none").is_some())
        .map(|e| e.text.clone())
        .unwrap_or_default()
}

/// What a clip made: the run, what it left (the snapshot), and whatever it
/// expected on screen after that isn't there.
pub struct Filmed {
    pub run: Run,
    pub outcome: String,
    pub unmet: Vec<String>,
}

/// `interaction` on `view` in `theme`, filmed.
pub fn film(interaction: &Interaction, view: View, theme: &str, filming: &Filming) -> Result<Filmed, String> {
    let view = interaction.view_in(view);
    let script = interaction.script(theme, view);
    let mut room = Fast::open_on(view, script.opens.as_deref().unwrap_or("song"), theme, (1280, 800))?;
    let run = runner::run(&script, &mut room, filming).map_err(|why| why.to_string())?;
    let tree = room.tree();
    let size = room.screen.size();
    let mut unmet = Vec::new();
    for want in interaction.expect.iter().flatten() {
        let (count, phrase) = match want.split_once(" of ") {
            Some((n, rest)) if n.trim().parse::<usize>().is_ok() => (n.trim().parse::<usize>().ok(), rest),
            _ => (None, want.as_str()),
        };
        let met = match count {
            Some(n) => room
                .words
                .count(phrase, &tree, size)
                .map(|have| (have == n, format!("{have} on screen"))),
            None => room.words.element(phrase, &tree, size).map(|_| (true, String::new())),
        };
        match met {
            Ok((true, _)) => {}
            Ok((false, have)) => unmet.push(format!("expected {want}, {have}")),
            Err(why) => unmet.push(format!("expected {want}: {why}")),
        }
    }
    Ok(Filmed {
        run,
        outcome: room.outcome(),
        unmet,
    })
}

/// Whether every step was done through the UI and everything expected is there.
pub fn done(filmed: &Filmed) -> Result<(), String> {
    let run = &filmed.run;
    if let Some(unmet) = filmed.unmet.first()
        && !run.reports.iter().any(|r| r.outcome.is_gap())
    {
        return Err(unmet.clone());
    }
    match run.reports.iter().find(|r| r.outcome.is_gap()) {
        None => Ok(()),
        Some(report) => Err(match &report.outcome {
            Outcome::Failed(why) | Outcome::FellBack(why) => format!("step {} ({}): {why}", report.step.index, report.step.says),
            _ => unreachable!("a gap is a failure or a fallback"),
        }),
    }
}

/// One row of the page: a gesture, its binding, where it comes from, and its clip's state.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub name: String,
    pub binding: String,
    pub from: &'static str,
    /// None: no clip yet. Some(Ok): done. Some(Err(why)): the clip fails.
    pub clip: Option<Result<(), String>>,
}

/// The mouse map's arrangement contexts, each a gesture the arrangement
/// should have: (context, modifiers, what it does), "No action" left out.
pub fn mouse_map() -> Vec<(String, String, String)> {
    #[derive(Facet)]
    struct Setting {
        ctx: String,
        mods: String,
        #[allow(dead_code)]
        behavior: String,
        desc: String,
    }
    #[derive(Facet)]
    struct Map {
        #[allow(dead_code)]
        name: String,
        #[allow(dead_code)]
        description: String,
        settings: Vec<Setting>,
    }
    let text = factory_settings::keymaps::MOUSE_PROFILE;
    let Ok(map) = facet_styx::from_str::<Map>(text) else {
        return Vec::new();
    };
    let arrangement = [
        "MM_CTX_ITEM",
        "MM_CTX_AREASEL",
        "MM_CTX_TRACK",
        "MM_CTX_RULER",
        "MM_CTX_ENV",
        "MM_CTX_CROSSFADE",
        "MM_CTX_ARRANGE",
        "MM_CTX_CURSORHANDLE",
        "MM_CTX_MARKER",
        "MM_CTX_REGION",
        "MM_CTX_TCP",
    ];
    map.settings
        .into_iter()
        .filter(|s| arrangement.iter().any(|a| s.ctx.starts_with(a)) && s.desc != "No action")
        .map(|s| (s.ctx, s.mods, s.desc))
        .collect()
}
