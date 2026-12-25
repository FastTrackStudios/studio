//! A made-up show on a rig of 29 groups, and an app round the pages that
//! does what they ask to its own copy: nothing here reaches a rig.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use dmx_out::{OutputStatus, Protocol, UniverseStatus};
use ignition_pages::pages::Pages;
use ignition_pages::shell::{IgnitionFrame, Output};
use launcher_model::address::{PatchedFixture, PhonePatch};
use launcher_model::busk::{Busk, BuskPress, Focus, GoMode, Hold, View};
use launcher_model::desk::{ColourPreset, DeskColumn, DeskEntry, DeskGroup, DeskParam, DeskPress, Family, PhoneDesk, StagePoint, Whose};
use launcher_model::ignition::{Ask, Cue, Shows};
use launcher_model::live_fx::LightAsk;
use launcher_model::looks::{PhoneLook, Step};
use launcher_model::navigation::{App, Opened, Tab, Where};
use launcher_model::{Does, Launcher, Row, RowKind, RunningOrder, SetFacts};
use launcher_view::{BuskShared, LauncherPage, LinkChip, RemoteBusk};

pub const GROUPS: [&str; 29] = [
    "Front wash",
    "Front spots",
    "Key light",
    "Band key",
    "Side L",
    "Side R",
    "Back wash",
    "Back spots",
    "Back beams",
    "Floor L",
    "Floor R",
    "Floor beams",
    "Drum riser",
    "Drum halo",
    "Movers 1",
    "Movers 2",
    "Movers 3",
    "Movers all",
    "Pars up",
    "Pars down",
    "Pixel bars",
    "Pixel tubes",
    "LED strips",
    "Blinders",
    "Strobes",
    "Audience",
    "House",
    "Haze lights",
    "Cyc",
];

const COLOURS: [(&str, &str); 10] = [
    ("Warm white", "#ffd9a0"),
    ("Amber", "#ff8a1f"),
    ("Red", "#ff2d2d"),
    ("Pink", "#ff4fb8"),
    ("Magenta", "#c02bff"),
    ("Congo", "#5a23d6"),
    ("Blue", "#2447ff"),
    ("Cyan", "#22d3ee"),
    ("Green", "#2fd16a"),
    ("White", "#ffffff"),
];

fn entry(id: u32, name: &str) -> DeskEntry {
    DeskEntry {
        id,
        name: name.to_owned(),
        swatch: Vec::new(),
        flash: false,
        live: false,
        held: false,
        off: false,
        level: None,
        effect: None,
        tags: Vec::new(),
    }
}

fn column(id: u32, name: &str, family: Family, entries: Vec<DeskEntry>) -> DeskColumn {
    DeskColumn {
        id,
        name: name.to_owned(),
        family,
        whose: Whose::Show,
        locked: false,
        active: true,
        level: 1.0,
        rate: 1.0,
        size: 1.0,
        phase: 0.0,
        entries,
    }
}

/// The desk: every group with a level, a colour, a position, a beam, an
/// effect and hits, in different states.
pub fn desk() -> PhoneDesk {
    let library = ignition_library::Library::shared();
    let effects = [
        "Pulse",
        "Chase",
        "Wave",
        "Sparkle",
        "Ballyhoo",
        "Fan sweep",
        "Breathe",
        "Ripple",
        "Random strobe",
        "Knight rider",
    ];
    let groups = GROUPS
        .iter()
        .enumerate()
        .map(|(g, name)| {
            let base = (g as u32 + 1) * 1000;
            let movers = name.contains("spots") || name.contains("Movers") || name.contains("beams");
            let levels = [("Out", 0.0), ("25", 0.25), ("50", 0.5), ("75", 0.75), ("Full", 1.0), ("Soft", 0.6)];
            let mut all = vec![
                column(
                    base,
                    "Level",
                    Family::Level,
                    levels
                        .iter()
                        .enumerate()
                        .map(|(n, (word, at))| DeskEntry {
                            level: Some(*at),
                            off: n == 0,
                            live: n == (g * 3 + 2) % 5,
                            ..entry(n as u32, word)
                        })
                        .collect(),
                ),
                column(
                    base + 1,
                    "Colour",
                    Family::Colour,
                    COLOURS
                        .iter()
                        .enumerate()
                        .map(|(n, (word, css))| DeskEntry {
                            swatch: vec![(*css).to_owned()],
                            live: n == (g / 4 + 1) % 10,
                            ..entry(n as u32, word)
                        })
                        .collect(),
                ),
            ];
            if movers {
                all.push(column(
                    base + 2,
                    "Position",
                    Family::Position,
                    [
                        "Home", "Centre", "Cross", "Fan out", "Up", "Audience", "Drums", "Singer", "Keys", "Bass", "Guitar",
                    ]
                    .iter()
                    .enumerate()
                    .map(|(n, word)| DeskEntry {
                        live: n == g % 8,
                        ..entry(n as u32, word)
                    })
                    .collect(),
                ));
                all.push(column(
                    base + 3,
                    "Beam",
                    Family::Beam,
                    ["Open", "Narrow", "Wide", "Prism", "Breakup", "Frost"]
                        .iter()
                        .enumerate()
                        .map(|(n, word)| DeskEntry {
                            live: n == g % 6,
                            ..entry(n as u32, word)
                        })
                        .collect(),
                ));
            }
            let mut fx = column(
                base + 4,
                "FX",
                Family::Fx,
                std::iter::once(DeskEntry {
                    off: true,
                    live: g % 7 != 0,
                    ..entry(0, "Off")
                })
                .chain(effects.iter().enumerate().map(|(n, word)| DeskEntry {
                    effect: Some((*word).to_owned()),
                    live: g % 7 == 0 && n == g % 10,
                    ..entry(n as u32 + 1, word)
                }))
                .collect(),
            );
            (fx.rate, fx.size, fx.phase) = (if g % 2 == 0 { 1.0 } else { 0.5 }, 0.7, 180.0);
            all.push(fx);
            all.push(column(
                base + 5,
                "Hits",
                Family::Hit,
                ["Bump", "Flash", "Strobe", "Blinder hit"]
                    .iter()
                    .enumerate()
                    .map(|(n, word)| DeskEntry {
                        flash: true,
                        tags: vec!["hit".to_owned()],
                        ..entry(n as u32, word)
                    })
                    .collect(),
            ));
            match g {
                2 => all[1].whose = Whose::Hand("you".to_owned()),
                6 => (all[0].whose, all[0].locked) = (Whose::Hand("you".to_owned()), true),
                14 => all[1].whose = Whose::Auto,
                _ => {}
            }
            DeskGroup {
                name: (*name).to_owned(),
                columns: all,
            }
        })
        .collect();
    let looks = library
        .looks
        .values()
        .filter(|look| !look.steps.is_empty())
        .enumerate()
        .map(|(n, look)| PhoneLook {
            id: n as u32 + 1,
            name: look.name.clone(),
            steps: look
                .steps
                .iter()
                .enumerate()
                .map(|(i, s)| Step {
                    id: i as u8,
                    name: s.name.clone(),
                    at: s.at,
                })
                .collect(),
            ..PhoneLook::default()
        })
        .collect();
    let presets = [
        ("Ember", [2, 1, 0]),
        ("Deep sea", [6, 7, 9]),
        ("Neon", [4, 7, 3]),
        ("Forest", [8, 0, 1]),
        ("Dusk", [5, 3, 1]),
        ("Ice", [9, 7, 6]),
    ]
    .iter()
    .map(|(name, of)| ColourPreset {
        name: (*name).to_owned(),
        colours: of.iter().map(|n| (COLOURS[*n].0.to_owned(), COLOURS[*n].1.to_owned())).collect(),
    })
    .collect();
    PhoneDesk {
        groups,
        looks,
        presets,
        colours: COLOURS.iter().map(|(name, css)| ((*name).to_owned(), (*css).to_owned())).collect(),
        library: effects
            .iter()
            .map(|name| {
                (
                    (*name).to_owned(),
                    vec![
                        "fx".to_owned(),
                        "hit".to_owned(),
                        "build".to_owned(),
                        "fill".to_owned(),
                        "final".to_owned(),
                        "stop".to_owned(),
                    ],
                )
            })
            .collect(),
        points: ["Stage left", "Centre", "Stage right", "Keys", "Drums"]
            .iter()
            .map(|p| (*p).to_owned())
            .collect(),
        stage: [
            ("Centre", 0.0, 0.5),
            ("Drums", 0.0, -2.5),
            ("Singer", 0.0, 2.0),
            ("Keys", -3.5, -0.5),
            ("Bass", 3.5, -0.5),
            ("Guitar", 3.0, 1.5),
        ]
        .iter()
        .map(|(name, across, down)| StagePoint {
            name: (*name).to_owned(),
            across: *across,
            down: *down,
        })
        .collect(),
        can_undo: true,
        ..PhoneDesk::default()
    }
}

/// The song's show: its sections as cues.
pub fn shows() -> Shows {
    let cues = [
        ("Intro", 0.0),
        ("Verse 1", 14.8),
        ("Chorus 1", 44.3),
        ("Turnaround", 73.8),
        ("Verse 2", 81.2),
        ("Chorus 2", 110.7),
        ("Bridge", 140.2),
        ("Build", 169.7),
        ("Drop", 184.5),
        ("Chorus 3", 199.2),
        ("Tag", 228.8),
        ("Outro", 243.5),
        ("Blackout", 262.0),
    ];
    Shows {
        names: vec!["Main show".to_owned(), "Acoustic".to_owned()],
        loaded: Some("Main show".to_owned()),
        cues: cues
            .iter()
            .map(|(name, at)| Cue {
                name: (*name).to_owned(),
                at: *at,
            })
            .collect(),
        playback: true,
    }
}

fn order() -> RunningOrder {
    let songs = [
        ("Northern Lights", "E", 128.0, 268.0),
        ("Paper Boats", "G", 74.0, 251.0),
        ("Hold the Line", "D", 140.0, 212.0),
        ("Undertow", "Bm", 96.0, 305.0),
        ("Long Way Home", "A", 82.0, 284.0),
        ("Satellites", "C", 132.0, 236.0),
    ];
    let rows = songs
        .iter()
        .enumerate()
        .map(|(n, (title, key, tempo, length))| Row {
            entry: setlist::EntryId(n as u64 + 1),
            what: RowKind::Song {
                number: n + 1,
                artist: None,
                key: Some((*key).to_owned()),
                tempo: Some(*tempo),
                length: Some(*length),
                folder: None,
            },
            title: (*title).to_owned(),
            notes: String::new(),
            segue: false,
            art: None,
        })
        .collect();
    RunningOrder {
        id: set_id(),
        name: "Friday Night".to_owned(),
        detail: String::new(),
        venue: String::new(),
        notes: String::new(),
        rows,
        cued: false,
        facts: SetFacts::default(),
        teams: Vec::new(),
        lights: Vec::new(),
        rigs: Vec::new(),
    }
}

fn set_id() -> setlist::SetlistId {
    setlist::SetlistId("friday".to_owned())
}

/// How the app starts: read from words, `tab=fx,view=queued,at=52`.
#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub size: (u32, u32),
    pub words: String,
}

/// The rig's addresses: three groups on two universes, two of them over
/// each other, one with no address.
fn patch() -> PhonePatch {
    let one = |chan: u32, name: &str, kind: &str, footprint: u16, address: Option<(u16, u16)>, group: &str| PatchedFixture {
        chan,
        name: name.to_owned(),
        kind: kind.to_owned(),
        footprint,
        addresses: address.into_iter().collect(),
        groups: vec![group.to_owned()],
        lamps: Vec::new(),
    };
    let mut fixtures: Vec<PatchedFixture> = (0..8)
        .map(|n| {
            one(
                101 + n,
                &format!("Front wash {}", n + 1),
                "LED Par RGBW, 8ch",
                8,
                Some((1, 1 + n as u16 * 8)),
                "Front wash",
            )
        })
        .collect();
    fixtures.extend((0..6).map(|n| {
        one(
            201 + n,
            &format!("Mover {}", n + 1),
            "Spot 250, 24ch",
            24,
            Some((1, 101 + n as u16 * 24)),
            "Movers 1",
        )
    }));
    fixtures.extend((0..4).map(|n| {
        one(
            301 + n,
            &format!("Blinder {}", n + 1),
            "Two-cell blinder, 2ch",
            2,
            Some((2, 1 + n as u16)),
            "Blinders",
        )
    }));
    fixtures.push(one(401, "Hazer", "Hazer, 2ch", 2, None, "Haze lights"));
    PhonePatch {
        venue: "Gearbox Theater".to_owned(),
        fixtures,
    }
}

/// What the wire says, for an output in this state.
fn wire(output: &Output) -> OutputStatus {
    let universe = |universe: u16, protocols: Vec<Protocol>| UniverseStatus {
        universe,
        protocols,
        sent: 1200,
        usb: None,
    };
    let fault = matches!(output, Output::Fault(_));
    OutputStatus {
        enabled: *output != Output::Off,
        blind: *output == Output::Blind,
        universes: vec![
            universe(1, vec![Protocol::Sacn]),
            universe(2, if fault { Vec::new() } else { vec![Protocol::Artnet] }),
        ],
        errors: if let Output::Fault(why) = output {
            vec![why.clone()]
        } else {
            Vec::new()
        },
    }
}

/// Everything the pages asked for, in order, as they asked it.
pub type Asked = Rc<RefCell<Vec<String>>>;

/// The busk as it stands after what was pressed, printed: given as a
/// context by a test that looks at it.
#[derive(Clone, Default)]
pub struct Standing(pub Rc<RefCell<String>>);

/// The song's place and the rig's desk, for a test that plays: given as a
/// context, filled as the page is made.
#[derive(Clone, Default)]
pub struct Moving(pub Rc<RefCell<Option<(Signal<f64>, Signal<PhoneDesk>)>>>);

fn starting(words: &str) -> (Busk, Tab, Output, f64, bool, bool) {
    let mut busk = Busk::default();
    (busk.auto, busk.energy, busk.focus, busk.preset, busk.bpm) = (false, 0.5, Focus::Ambient.at(), 1, 128.0);
    busk.look = Some("Cinematic Hang".to_owned());
    let (mut tab, mut output, mut at, mut show, mut home) = (Tab::Ignition, Output::Live, 52.0, false, false);
    for word in words.split(',').map(str::trim) {
        match word.split_once('=').unwrap_or((word, "")) {
            ("tab", "show") => tab = Tab::Cues,
            ("tab", "looks") => tab = Tab::Looks,
            ("tab", "colours") => tab = Tab::LightColours,
            ("tab", "groups") => tab = Tab::LightMacros,
            ("tab", "fx") => tab = Tab::LightFx,
            ("tab", "rig") => tab = Tab::Rig,
            ("at", seconds) => at = seconds.parse().unwrap_or(at),
            ("show", _) => show = true,
            ("home", _) => home = true,
            ("auto", _) => (busk.auto, busk.plan_mode) = (true, false),
            ("queued", _) => {
                (busk.view, busk.go, busk.pending.energy, busk.pending.focus) =
                    (View::Queued, GoMode::Queued, Some(0.8), Some(Focus::All.at()))
            }
            ("blind", _) => (busk.view, busk.go) = (View::Blind, GoMode::Queued),
            ("black", _) => busk.hold = Some(Hold::BlackOut),
            ("lead", _) => (busk.focus, busk.leads) = (Focus::Lead.at(), vec!["Centre".to_owned()]),
            ("held", _) => output = Output::Blind,
            ("fault", _) => output = Output::Fault("Universe 2: no answer from the node".to_owned()),
            _ => {}
        }
    }
    (busk, tab, output, at, show, home)
}

/// `link=…`: the chip's words and its dot.
fn link_of(state: &str) -> (&'static str, &'static str) {
    match state {
        "up" => ("Lights · voyager ● 12 ms", "green"),
        "late" => ("Lights · voyager ● late 1.4 s", "amber"),
        "lost" => ("Lights · voyager ● lost 4 s", "red"),
        "waiting" => ("Lights · voyager ● connecting", "grey"),
        _ => ("On this phone", "here"),
    }
}

/// The app: the window, the Launcher and Ignition's page in it.
#[component]
pub fn MadeUp(state: State) -> Element {
    let (busk, tab, out, seconds, show, home) = use_hook(|| starting(&state.words));
    let asked: Asked = use_context();
    let shared = use_context_provider(|| BuskShared(Signal::new(busk)));
    let standing = try_use_context::<Standing>();
    use_effect(move || {
        let now = format!("{:#?}", shared.0.read());
        if let Some(standing) = &standing {
            *standing.0.borrow_mut() = now;
        }
    });
    // Linked to a lights machine, or able to be: its chip and its sheet.
    let link = use_hook(|| {
        state
            .words
            .split(',')
            .find_map(|word| word.trim().strip_prefix("link="))
            .map(link_of)
    });
    let sheet = asked.clone();
    let open_sheet = use_callback(move |()| sheet.borrow_mut().push("LinkSheet".to_owned()));
    let sent = asked.clone();
    let remote = use_callback(move |press: BuskPress| sent.borrow_mut().push(format!("Sent({press:?})")));
    use_hook(|| {
        if let Some((words, dot)) = link {
            provide_context(LinkChip(Signal::new(Some((words.to_owned(), dot.to_owned()))), Some(open_sheet)));
            if dot != "here" {
                provide_context(RemoteBusk(remote));
            }
        }
    });
    let size = use_signal(|| Some((f64::from(state.size.0), f64::from(state.size.1))));
    // The set's songs, a wide window's tabs.
    let songs = use_signal(|| ["Steady Ground", "Paper Boats", "Harbor Lights"].map(str::to_owned).to_vec());
    let mut open_song = use_signal(|| Some(0));
    let signing = asked.clone();
    let signed_out = state.words.split(',').any(|word| word == "signed-out");
    use_hook(move || {
        if signed_out {
            let press = move |()| signing.borrow_mut().push("SignIn".to_owned());
            provide_context(launcher_view::editing::SignIn(Callback::new(press)));
        }
    });
    let pressed_song = asked.clone();
    let on_song = move |n: usize| {
        open_song.set(Some(n));
        pressed_song.borrow_mut().push(format!("Song({n})"));
    };
    rsx! {
        IgnitionFrame { title: "Ignition", size,
            tabs: rsx! { ignition_pages::shell::SongTabs { songs, open: open_song, on_song } },
            Inside { tab, out, seconds, show, home, asked: AskedHere(asked), width: f64::from(state.size.0) }
        }
    }
}

#[derive(Clone)]
struct AskedHere(Asked);

impl PartialEq for AskedHere {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[component]
fn Inside(tab: Tab, out: Output, seconds: f64, show: bool, home: bool, asked: AskedHere, width: f64) -> Element {
    let log = asked.0;
    // Signed out there is no set to have open.
    let signed_out = launcher_view::editing::use_sign_in().is_some();
    let mut at = use_signal(|| Where {
        app: App::Ignition,
        stack: vec![if signed_out { Opened::Realtime } else { Opened::Setlist(set_id()) }],
        tab: Some(tab),
        ..Where::default()
    });
    let mut desk = use_signal(desk);
    let mut output = use_signal(|| out);
    let mut playhead = use_signal(|| seconds);
    let mut playing = use_signal(|| true);
    let moving = try_use_context::<Moving>();
    use_hook(|| {
        if let Some(Moving(moving)) = moving {
            *moving.borrow_mut() = Some((playhead, desk));
        }
    });
    let mut manual = use_signal(|| !show);
    let launcher = use_signal(Launcher::default);
    let running = use_signal(|| (!signed_out).then(order));
    let (session, song) = (use_signal(|| None), use_signal(|| None));
    let width = use_signal(|| width);
    let shell = ignition_pages::shell::use_shell();
    use_hook(|| {
        let mut on = shell.home;
        on.set(home);
    });
    let wire = use_memo(move || Some(wire(&output.read())));
    let say = {
        let log = log.clone();
        move |words: String| log.borrow_mut().push(words)
    };
    let page = rsx! {
        Pages {
            tab: at.read().tab().unwrap_or(Tab::Ignition),
            feed: rsx! { div { style: "position:absolute; inset:0; background:radial-gradient(circle at 30% 0%, #3557ff 0%, transparent 45%), radial-gradient(circle at 70% 0%, #ff4fb8 0%, transparent 45%), #050507;" } },
            shows: shows(),
            at: playhead,
            desk: Some(desk.into()),
            manual: manual(),
            patch: patch(),
            wire: Some(wire.into()),
            on_address: { let say = say.clone(); move |press| say(format!("{press:?}")) },
            on_test: { let say = say.clone(); move |press| say(format!("{press:?}")) },
            venue: "Gearbox Theater",
            on_settings: { let say = say.clone(); move |()| say("Settings".to_owned()) },
            output: output(),
            on_output: { let say = say.clone(); move |()| {
                say("Output".to_owned());
                let next = if output() == Output::Live { Output::Blind } else { Output::Live };
                output.set(next);
            } },
            on_light: { let say = say.clone(); move |ask: LightAsk| {
                say(format!("{ask:?}"));
                if let LightAsk::Gel { name, css, columns } = &ask {
                    let mut desk = desk.write();
                    for column in desk.groups.iter_mut().flat_map(|group| &mut group.columns).filter(|column| columns.contains(&column.id)) {
                        let id = column.entries.len() as u32;
                        column.entries.push(DeskEntry { swatch: vec![css.clone()], ..entry(id, name) });
                    }
                }
                if let LightAsk::Open(tab) = ask {
                    let next = at.peek().show_tab(tab);
                    at.set(next);
                }
            } },
            on_desk: { let say = say.clone(); move |press: DeskPress| {
                say(format!("{press:?}"));
                pressed(&mut desk.write(), &press);
            } },
            on_ask: { let say = say.clone(); move |ask: Ask| {
                say(format!("{ask:?}"));
                match ask {
                    Ask::Cue(seconds) => playhead.set(seconds),
                    Ask::Manual(on) => manual.set(on),
                    Ask::Load(_) => {}
                }
            } },
            playing: playing(),
            progress: rsx! { div { style: "position:absolute; left:0; right:0; top:4px; height:28px; background:#24262b; border-radius:6px;", div { style: "width:19%; height:28px; background:#7a4315; border-radius:6px;" } } },
        }
    };
    rsx! {
        div { style: "position:absolute; inset:0;",
            LauncherPage { home: launcher, at, order: running, session, song, width, page, foot: false,
                on_does: move |does: Does| {
                    say(format!("{does:?}"));
                    match does {
                        Does::Go(next) => at.set(next),
                        Does::StepSong(by) => { let next = at.peek().step_song(by, 6); at.set(next); }
                        Does::Listen { .. } => playing.toggle(),
                        _ => {}
                    }
                },
            }
        }
    }
}

/// `press` done to the copy: what the pages show after it.
fn pressed(desk: &mut PhoneDesk, press: &DeskPress) {
    let mut columns = desk.groups.iter_mut().flat_map(|group| &mut group.columns);
    match press {
        DeskPress::Select { column, entry } => {
            if let Some(column) = columns.find(|each| each.id == *column) {
                column.whose = Whose::Hand("you".to_owned());
                for each in &mut column.entries {
                    each.live = each.id == *entry;
                }
            }
        }
        DeskPress::Param { column, param, value } => {
            if let Some(column) = columns.find(|each| each.id == *column) {
                match param {
                    DeskParam::Level => column.level = *value,
                    DeskParam::Rate => column.rate = *value,
                    DeskParam::Size => column.size = *value,
                    DeskParam::Phase => column.phase = *value,
                    DeskParam::Fade => {}
                }
            }
        }
        DeskPress::Release { column } => {
            if let Some(column) = columns.find(|each| each.id == *column) {
                column.whose = Whose::Show;
            }
        }
        _ => {}
    }
}
