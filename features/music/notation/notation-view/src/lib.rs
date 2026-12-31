//! The chart view: the engraved master rhythm chart, edited on the page in
//! four input modes, MuseScore's (keyflow-lang's note input): **Normal**
//! (select, move, type a chord symbol, a key, words, rename and move
//! sections, delete), **by note name** (N: a duration, then a letter),
//! **by duration** (Shift+N: the pitch, then the duration) and **via
//! syntax** (Ctrl+T: Keyflow's text typed at the cursor). A whole chart is
//! still read and written as `.kf` (import, export); there is no second,
//! synced text pane. It is also the performer's Music Stand: the bar
//! playing is lit and followed, a press on a bar seeks there.
//!
//! What draws what (#945, the decision): the engraver owns the music's
//! geometry; the look's pages draw everything else. The paper is the
//! page `notation.paper` (its slot `engraving` the engraver's page); the
//! bar playing, the beat sounding in it (the playback cursor, [`playing`])
//! and the status line are `notation.playing`, `notation.beat` and
//! `notation.status`; the selection, the caret and what is typed are the
//! chart tool's marks (`notation.selection`, `notation.caret`,
//! `notation.typing`), drawn by the tool host on the published geometry.
//! A theme restyles all of it except where a notehead sits.
//!
//! Editing goes through the shared tool interface (#1138): the page
//! publishes `tool::Geometry`, its tools ([`tools::ChartTool`],
//! `keyflow.chart`) are mounted in a `tool_host` host, and what they
//! commit is the chart's actions.
//!
//! - [`engraving`]: the chart engraved, and its geometry.
//! - [`tools`]: the chart's tool; [`gesture`] (Normal mode) and [`modes`]
//!   (the note input modes, on keyflow-lang's) are its pure steps, [`keys`]
//!   their keys.

mod before;
pub mod engraving;
mod frets;
pub mod gesture;
pub mod heard;
pub mod ink;
pub mod keys;
pub mod marked;
mod menu;
pub mod modes;
pub mod picks;
pub mod pictures;
pub mod playing;
mod regroup;
mod rhythm;
pub mod shadow;
pub mod similar;
pub mod syllables;
pub mod symbols;
pub mod tools;
pub mod touch;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use ::theme::look::Look;
use ::theme::pages::Values;
use chart::{ChartAction, ChartPage, ChartViewAction};
use dioxus::prelude::*;
use keyflow_lang::edit::Mode;
use tool::{Anchor, Geometry, Point, Profile, Rect};
use tool_host::host::{Host, Raw};

use crate::engraving::Engraved;
use crate::modes::Model;
use crate::pictures::{Ask, Drawer, Fit, Picture};
use crate::tools::{ChartTool, Context, PRESSABLE, Shared};

/// The names scripts and the showcase find things by (the same names the
/// retired bars-and-chords view had, where the thing is still there).
pub const POINTING: &[(&str, &str)] = &[
    ("the chart", "[data-engraved-page]"),
    ("the engraved page", "[data-engraved-page]"),
    ("the status line", "[data-notation-status]"),
    ("the page's press layer", "[data-engraved-press]"),
    ("bar {bar} of the chart", "[data-kind=bar][data-bar={bar}]"),
    ("the number of bar {bar}", "[data-kind=measure-number][data-bar={bar}]"),
    ("beat {beat} of bar {bar}", "[data-kind=beat][data-bar={bar}][data-beat={beat}]"),
    (
        "the chord on beat {beat} of bar {bar}",
        "[data-kind=chord][data-bar={bar}][data-beat={beat}]",
    ),
    (
        "the note on beat {beat} of bar {bar}",
        "[data-kind=note][data-bar={bar}][data-beat={beat}]",
    ),
    (
        "the rest on beat {beat} of bar {bar}",
        "[data-kind=rest][data-bar={bar}][data-beat={beat}]",
    ),
    ("the heading of section {section}", "[data-kind=section][data-section={section}]"),
    ("the {name} heading", "[data-kind=section][data-name={name}]"),
    ("the bar playing", "[data-overlay=notation-playing]"),
    ("the beat playing", "[data-overlay=notation-beat]"),
    ("the note about to be entered", "[data-overlay=notation-shadow]"),
    ("the box being dragged", "[data-overlay=notation-box]"),
];

/// The status line's height, pixels.
const STATUS_H: f64 = 24.0;

/// The tool profile: a press on anything the chart publishes takes up the
/// chart's tool, whatever keys are held. A theme's profile goes over it.
pub fn profile() -> Profile {
    let picks = PRESSABLE
        .iter()
        .copied()
        .chain(["page"])
        .map(|over| tool::Pick {
            over: over.into(),
            held: None,
            on: tool::Trigger::default(),
            tool: tools::ID.into(),
        })
        .collect();
    Profile {
        name: "keyflow".into(),
        picks,
    }
}

/// The chart's keys as a window's keymap decides them (Session's `chart`
/// context): given to the page, it keeps only what's typed into a field
/// ([`keys::is_typing`]) and lets every other key go on to the window,
/// which runs what it's bound to back here ([`WindowKeys::run`]). Without
/// it the page reads its own keys ([`keys::action_for`]).
#[derive(Clone, Default)]
pub struct WindowKeys(Rc<RefCell<Served>>);

/// What runs a chart view's action on the chart shown.
type RunAction = Rc<dyn Fn(ChartViewAction)>;

/// What selects on the chart shown.
type Select = Rc<dyn Fn(gesture::Selected)>;

/// What types a key into the field the chart shown has open (a chord, a
/// name, words): whether it took it.
pub(crate) type TypeKey = Rc<dyn Fn(&str, keys::Held) -> bool>;

/// What moves everything the chart shown holds by a bar's or a section's
/// number to where [`Renumbered`] says it is now.
type Renumber = Rc<dyn Fn(&Renumbered<'_>)>;

/// Where each bar and each section is after an edit made elsewhere (by its
/// number, from 1, before it); none: it was taken out.
pub struct Renumbered<'a> {
    pub bar: &'a dyn Fn(u32) -> Option<u32>,
    pub section: &'a dyn Fn(u32) -> Option<u32>,
}

/// What enters a key of an app's piano on the chart shown, by its MIDI
/// number, or adds it to the chord of the note entered last.
type PlayKey = Rc<dyn Fn(i32, bool)>;

/// The chart shown: what runs its actions, what selects on it, and
/// whether it's editing.
#[derive(Default)]
struct Served {
    run: Option<RunAction>,
    select: Option<Select>,
    type_key: Option<TypeKey>,
    play_key: Option<PlayKey>,
    renumber: Option<Renumber>,
    editing: bool,
}

impl PartialEq for WindowKeys {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl WindowKeys {
    /// Whether the chart shown is editing (an input mode, or something
    /// selected): keys pressed in it are its context's. Reading, they're
    /// the window's (B the browser, Space play).
    #[must_use]
    pub fn is_editing(&self) -> bool {
        self.0.borrow().editing
    }

    /// `action` run by the chart shown, as its key would.
    ///
    /// # Errors
    ///
    /// No chart is shown to run it.
    pub fn run(&self, action: ChartViewAction) -> Result<(), String> {
        let run = self.0.borrow().run.clone();
        let run = run.ok_or_else(|| "no chart is shown in this window".to_owned())?;
        run(action);
        Ok(())
    }

    /// `selected` selected on the chart shown, as a press there would
    /// (an app's own panel naming a bar or a beat: the text's caret).
    ///
    /// # Errors
    ///
    /// No chart is shown to select on.
    pub fn select(&self, selected: gesture::Selected) -> Result<(), String> {
        let select = self.0.borrow().select.clone();
        let select = select.ok_or_else(|| "no chart is shown in this window".to_owned())?;
        select(selected);
        Ok(())
    }

    /// `name` typed into the field the chart shown has open, as the page
    /// takes it when it has the keyboard (a key pressed while a palette's
    /// button has it). Whether it was typed: false with no field open.
    #[must_use]
    pub fn type_key(&self, name: &str, held: keys::Held) -> bool {
        let type_key = self.0.borrow().type_key.clone();
        type_key.is_some_and(|type_key| type_key(name, held))
    }

    /// The key `midi` of an app's piano pressed: its note entered where the
    /// input is, or (`joined`) added to the chord of the one before.
    ///
    /// # Errors
    ///
    /// No chart is shown to enter it on.
    pub fn play_key(&self, midi: i32, joined: bool) -> Result<(), String> {
        let play = self.0.borrow().play_key.clone();
        play.ok_or_else(|| "no chart is shown in this window".to_owned())?(midi, joined);
        Ok(())
    }

    /// The chart shown is another text from now on, by an edit made
    /// elsewhere: what's selected, being typed or entered, and held by the
    /// pointer goes with its bar. No chart shown: nothing holds a bar.
    pub fn renumber(&self, now: &Renumbered<'_>) {
        let renumber = self.0.borrow().renumber.clone();
        if let Some(renumber) = renumber {
            renumber(now);
        }
    }

    fn serve(&self, run: &RunAction, select: &Select, type_key: &TypeKey, play_key: &PlayKey, renumber: &Renumber, editing: bool) {
        *self.0.borrow_mut() = Served {
            run: Some(run.clone()),
            select: Some(select.clone()),
            type_key: Some(type_key.clone()),
            play_key: Some(play_key.clone()),
            renumber: Some(renumber.clone()),
            editing,
        };
    }

    /// The chart that served `run` gone: nothing shown runs them.
    fn leave(&self, run: &RunAction) {
        let mut served = self.0.borrow_mut();
        if served.run.as_ref().is_some_and(|serving| Rc::ptr_eq(serving, run)) {
            *served = Served::default();
        }
    }
}

/// Where the page's editing is: what [`EngravedPage`]'s `onstate` is told.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PageState {
    /// The note input's state: its mode, the next duration, the accidental
    /// and rest armed, the cursor.
    pub input: keyflow_lang::edit::InputState,
    /// Normal mode's selection.
    pub selected: gesture::Selected,
    /// What the notes and rests selected have in common, when some are.
    pub notes: Option<keyflow_lang::edit::notes::Common>,
    /// The mark selected alone, when one is.
    pub marked: Option<marked::Marked>,
    /// The field open on the page, and what's in it.
    pub typing: Option<gesture::Typing>,
    /// What the status line says.
    pub status: String,
    /// Why the last input did nothing, or what it did: what the status line
    /// says first, for a host whose page has none.
    pub said: Option<String>,
    /// What the pointer is over on the chart.
    pub hovered: gesture::Selected,
    /// Whether the page was last pressed by a finger or a pencil.
    pub touched: bool,
    /// The scale where the input is: what duration mode's degrees are.
    pub scale: keyflow_lang::edit::Scale,
    /// What the note in hand is called, in note input
    /// ([`keyflow_lang::edit::InputState::hand_name`]).
    pub hand: Option<String>,
    /// Keyflow's text typed and not yet written, in its mode.
    pub typed: String,
}

/// The chart view's tools and what they work over, made once.
#[derive(Clone)]
struct Tools {
    host: Rc<RefCell<Host<ChartAction>>>,
    context: Shared,
}

impl Tools {
    /// The selection, what is typed and the input mode: what a key the
    /// chart uses changes.
    fn state(&self) -> (gesture::Editing, modes::Input) {
        let context = self.context.borrow();
        (context.editing.clone(), context.input.clone())
    }

    fn new() -> Tools {
        let context: Shared = Rc::new(RefCell::new(Context::default()));
        let host = Host::new(vec![Box::new(ChartTool::new(context.clone()))], profile());
        Tools {
            host: Rc::new(RefCell::new(host)),
            context,
        }
    }

    /// The chart's tool armed: it has the keys while no gesture holds them.
    fn arm(&self) {
        self.host.borrow_mut().arm(tools::ID);
    }
}

/// The chart view of `text` (the chart as `.kf`, read from the chart
/// item), edited in the input modes: every change to the chart goes to
/// `execute` as a [`ChartAction`]. `page` is the same chart as the chart's
/// page reads it (bar numbers, beats, what's pushed).
#[component]
pub fn EngravedPage(
    text: String,
    page: ChartPage,
    execute: Callback<ChartAction, Result<(), String>>,
    /// The chart's text as written, where `text` is it at another pitch, bar
    /// for bar (a transposing instrument's part): notes copied are its.
    #[props(default)]
    written: Option<String>,
    /// What is drawn for `text`, bar for bar it, where the reader leaves
    /// some of it out: what is edited is `text`.
    #[props(default)]
    drawn: Option<String>,
    /// Several edits done as one, undone as one. None: one at a time.
    #[props(default)]
    execute_all: Option<Callback<Vec<ChartAction>, Result<(), String>>>,
    /// A count of the chart's changes: the geometry's revision.
    #[props(default)]
    revision: u64,
    /// The width it has, pixels: the printed page is fitted to it (never
    /// above 100%), or on a narrow screen the chart is laid out again at
    /// that width (`engraving::Room`). None draws the page at 100%.
    #[props(default)]
    width: Option<f32>,
    /// A music stand's page (a stage's chart screen): the page fitted so
    /// a whole page and the first line of the next fill the view's height
    /// (above 100% too), centred; while editing (an input mode, or
    /// something selected) the input sidebar takes the width it leaves.
    #[props(default)]
    stand: bool,
    /// The song it is, by its title: named in the status line. Another
    /// song is another chart: the last one's pages never stay up while
    /// the new one is drawn, nor when it doesn't read.
    #[props(default)]
    song: String,
    /// What the status line begins with, when it isn't the song's name (a
    /// window that names the song elsewhere: a phone's). It is then laid
    /// over the page's top, and only while it says something: a phone has
    /// no height for an empty line.
    #[props(default)]
    line: Option<String>,
    /// Where the song is, seconds (negative: nowhere): the bar playing is
    /// lit and the page follows it, as a Music Stand does.
    #[props(default = -1.0)]
    playhead: f64,
    /// Told the time a pressed bar plays at: the song goes there.
    #[props(default)]
    onseek: Option<EventHandler<f64>>,
    /// Only read, never edited (Home's chart of a song not open): no
    /// status line, which only says the editing state.
    #[props(default)]
    reading: bool,
    /// No status line at all, editing or not (Home's chart: every pixel
    /// of height is the page's).
    #[props(default)]
    quiet: bool,
    /// The column in pages that fit a view this tall, pixels, each showing
    /// the start of the next under it (a phone's chart).
    #[props(default)]
    paged: Option<f64>,
    /// With `paged`: the view is that tall now, so it stops at whole pages
    /// and playing turns them (else a page is taller than the view, and is
    /// scrolled within).
    #[props(default)]
    whole_pages: bool,
    /// With `paged`: the same column with no page's end in it (a phone's
    /// chart while it is edited).
    #[props(default)]
    unbroken: bool,
    /// A tap on the chart is told here instead of selecting what's under it;
    /// a tap near the left or the right edge turns the page.
    #[props(default)]
    ontap: Option<EventHandler<()>>,
    /// The printed page edge to edge across `width`, no margin around it
    /// and never reflowed (a phone's chart: the sheet of paper itself,
    /// as wide as the screen).
    #[props(default)]
    bleed: bool,
    /// A snippet, not a chart: engraved content-sized across `width`, no
    /// page and no title ([`engraving::Room::Snippet`]).
    #[props(default)]
    snippet: bool,
    /// The keys decided by the window's keymap ([`WindowKeys`]); none: the
    /// page's own.
    #[props(default)]
    keys: Option<WindowKeys>,
    /// Whether the keyboard is the page's: false while something of the
    /// window's over it is typed in, and taken back once that is gone.
    #[props(default = true)]
    keyboard: bool,
    /// Counts the times the window asked the page to take the keyboard
    /// (another chart shown, Escape in the text): each one more takes it
    /// once, so a field pressed after it keeps it.
    #[props(default)]
    keyboard_asked: u64,
    /// Told where the editing is whenever it changes (the input mode, the
    /// next note's duration, the selection, the status line's words): an
    /// app's own bars light what's chosen and insert where it is.
    #[props(default)]
    onstate: Option<EventHandler<PageState>>,
    /// Something an app's own panel points at (the text under the pointer
    /// in its Text panel): outlined on the page.
    #[props(default)]
    hint: Option<gesture::Selected>,
    /// Everyone else on the chart: what each has selected, outlined in
    /// their colour with their name.
    #[props(default)]
    others: Vec<Someone>,
    /// Told where the pointer is over the page as it moves (the bar it's
    /// nearest and how far across and down it, 0 to 1), none as it leaves:
    /// what an app shows everyone else.
    #[props(default)]
    onpoint: Option<EventHandler<Option<(u32, f64, f64)>>>,
    /// Told where a menu is asked for (a right press on a bar or in one,
    /// outside note input), the window's pixels: what's under it is selected
    /// by then, unless it was. None: a right press is any other press.
    #[props(default)]
    onmenu: Option<EventHandler<(f64, f64)>>,
    /// Told what is to be heard by itself for a moment: the notehead or chord
    /// symbol pressed, the note or chord an edit here made ([`heard`]).
    #[props(default)]
    onstrike: Option<EventHandler<heard::Struck>>,
    /// The reader's own marks over the chart, drawn on their bars.
    #[props(default)]
    annotations: annotations::Annotations,
    /// The pen they're making marks with: every press on the page is its.
    #[props(default)]
    pen: Option<ink::Pen>,
    /// Told each mark made and each rubbed out.
    #[props(default)]
    onannotate: Option<EventHandler<annotations::AnnotationAction>>,
    /// What's said while nothing is written yet; none: "No chart for this
    /// song." (Keyflow's new chart says how to start one.)
    #[props(default)]
    empty: Option<String>,
    /// A tap selects from what's selected to there, as Shift-pressing does.
    #[props(default)]
    extending: bool,
    /// Told how many fingers tapped the page together (two: undo).
    #[props(default)]
    onfingers: Option<EventHandler<usize>>,
    /// A chord carried by finger from one beat (bar, beat) to another; none:
    /// chords stay where they are.
    #[props(default)]
    onchord: Option<Callback<[(u32, u32); 2], Result<(), String>>>,
    /// How near the page is held while it's edited by finger; none: only as
    /// near as note input needs.
    #[props(default)]
    aim: Option<touch::Aim>,
    /// Counts the charts opened here: a new one is shown as it's read, its
    /// whole line across the view, however near the last one was pinched.
    #[props(default)]
    opened: u64,
    /// Told what the chart opens with (its title, tempo, key, meter) as it's
    /// pressed on the page, reading or selecting; none: a press there is any
    /// other.
    #[props(default)]
    onopening: Option<EventHandler<engraving::Opening>>,
    /// What stands where the title goes, given for a chart that has none: on
    /// the screen only, never in what is printed or saved.
    #[props(default)]
    untitled: Option<String>,
) -> Element {
    let look = ::theme::current::use_look();
    // The selections' overlays, by what they were made for.
    let highlights = use_hook(|| Rc::new(RefCell::new(Highlights::default())));
    let tools = use_hook(Tools::new);
    // Bumped after every input: what the tool draws and says is read again.
    let mut moved = use_signal(|| 0_u64);
    let mut refused = use_signal(|| None::<String>);
    // The edits made here, counted, and where the page was at each: undo
    // and redo bring it back with the text.
    let mut edits = use_signal(|| 0_u64);
    let before = use_hook(|| Rc::new(RefCell::new(before::Before::default())));
    let mut scroller: Signal<Option<Rc<MountedData>>> = use_signal(|| None);
    // The page, to take the keys: focused when it mounts and on every press.
    let mut root: Signal<Option<Rc<MountedData>>> = use_signal(|| None);
    let typed_beside = aim.is_some_and(|aim| aim.typed);
    let focus = move || {
        if let Some(root) = root.peek().clone().filter(|_| !typed_beside) {
            spawn(async move {
                // A page that can't take focus keeps the keys where they are.
                let _ = root.set_focus(true).await;
            });
        }
    };
    use_effect(use_reactive!(|(keyboard, keyboard_asked)| {
        let _ = keyboard_asked;
        if keyboard {
            focus();
        }
    }));
    // The pages are engraved and painted on a thread of their own
    // (`pictures`): asked for what's wanted, they come back finished, and
    // the window only places them.
    let drawer = use_hook(|| Rc::new(Drawer::new()));
    let mut ready = use_signal(|| None::<Rc<pictures::Drawn>>);
    use_hook(|| {
        let drawer = drawer.clone();
        spawn(async move {
            loop {
                let drawn = drawer.drawn().await;
                ready.set(Some(Rc::new(drawn)));
            }
        })
    });
    let asking = use_hook(|| Rc::new(RefCell::new(Asking::default())));
    // The last engraving that worked, placed: a text that doesn't read yet
    // keeps it on screen (the page never vanishes mid-thought).
    let last = use_hook(|| Rc::new(RefCell::new(None::<Shown>)));
    // The view's own size, as laid out (a stand fits its page to it).
    let mut pane = use_signal(|| None::<(f64, f64)>);
    let (room, margin) = match (width, paged) {
        (Some(width), Some(height)) if unbroken => (engraving::Room::strip(f64::from(width), height.round()), engraving::COLUMN_MARGIN),
        (Some(width), Some(height)) => (engraving::Room::paged(f64::from(width), height.round()), engraving::COLUMN_MARGIN),
        (Some(width), None) => engraving::Room::for_view(f64::from(width)),
        (None, _) => (engraving::Room::FULL, engraving::VIEW_MARGIN),
    };
    let column = !stand
        && !snippet
        && !bleed
        && matches!(
            room,
            engraving::Room::Reflow { .. } | engraving::Room::Paged { .. } | engraving::Room::Strip { .. }
        );
    let fit = match (stand, pane()) {
        (true, Some((width, height))) => Some(Fit::Stand {
            width,
            height,
            margin: engraving::VIEW_MARGIN,
        }),
        // A stand waits to be measured (a page engraved for no room is thrown away).
        (true, None) => None,
        (false, _) if snippet => Some(Fit::Room(engraving::Room::Snippet {
            width: width.map_or(engraving::A4_WIDTH, |width| {
                ((f64::from(width) - 2.0 * engraving::VIEW_MARGIN) / engraving::SCALE).max(engraving::READING_WIDTH)
            }),
        })),
        // The printed page, never reflowed: a phone shows the page's own
        // four bars a line, the page shrunk to the screen's width.
        (false, _) if bleed => Some(Fit::Room(width.map_or(engraving::Room::FULL, |width| engraving::Room::Page {
            zoom: engraving::fit_width(f64::from(width) + 2.0 * engraving::FIT_MARGIN, engraving::A4_WIDTH),
        }))),
        (false, _) => Some(Fit::Room(room)),
    };
    let margin = match () {
        () if bleed => "0 auto".to_owned(),
        // Under the last page, the room the start of a next would take: it
        // reaches the view's top as the others do.
        () if column && paged.is_some() => format!("{margin}px auto {}px", engraving::COLUMN_GAP + engraving::NEXT_PAGE_SHOWS),
        () if column => format!("{margin}px auto"),
        () => format!("{}px auto", engraving::VIEW_MARGIN),
    };
    // A column's edge is blank paper: a scroll bar may lie over it, and the
    // column never scrolls sideways for one.
    let sideways = if column { "hidden" } else { "auto" };
    let whole_pages = whole_pages && column && paged.is_some();
    let snaps = if whole_pages { "y mandatory" } else { "none" };
    if let Some(fit) = fit.filter(|_| !text.trim().is_empty()) {
        asking
            .borrow_mut()
            .ask(&drawer, &song, drawn.as_ref().unwrap_or(&text), revision, fit, &look);
    }
    let model = use_memo(use_reactive((&text,), move |(text,)| Model::read(&text).ok().map(Rc::new)));
    let as_written = use_memo(use_reactive((&written,), move |(written,)| {
        Model::read(&written?).ok().map(Rc::new)
    }));
    // What the tool works over, kept current.
    {
        let mut context = tools.context.borrow_mut();
        context.page = page.clone();
        context.model = model.read().clone();
        context.written = as_written.read().clone();
        before.borrow_mut().shown(&mut context, &song, &text, *edits.peek());
    }
    // What the last edit made, heard now that the chart has it.
    let mut ear = use_hook(|| CopyValue::new(heard::Ear::default()));
    let struck = ear.write().hear(&tools.context.borrow());
    if let (Some(struck), Some(onstrike)) = (struck, onstrike) {
        // After this drawing: it isn't kept waiting for the sound.
        spawn(async move { onstrike.call(struck) });
    }
    // Another song's pages never stay up, nor what was drawn for it.
    if last.borrow().as_ref().is_some_and(|shown| shown.song != song) {
        *last.borrow_mut() = None;
    }
    let problem = match ready.read().as_deref().filter(|drawn| *drawn.song == *song) {
        _ if text.trim().is_empty() => Some(empty.clone().unwrap_or_else(|| "No chart for this song.".to_owned())),
        Some(pictures::Drawn {
            engraved: Ok(engraved),
            pictures,
            ..
        }) => {
            let mut last = last.borrow_mut();
            if last.as_ref().is_none_or(|shown| !Arc::ptr_eq(&shown.engraved, engraved)) {
                *last = Some(Shown::of(&song, engraved, pictures, &page));
            }
            None
        }
        Some(pictures::Drawn { engraved: Err(why), .. }) => Some(why.clone()),
        None => None,
    };
    if text.trim().is_empty() {
        *last.borrow_mut() = None;
    }
    let shown = last.borrow().clone();
    tools.context.borrow_mut().words = shown.as_ref().map(|shown| shown.engraved.words.clone()).unwrap_or_default();
    // A drawing asked for and not back yet: what's shown is of the text
    // before (a harness waits on it, never on a clock).
    let drawing = {
        let asked = asking.borrow().asked;
        asked > 0 && ready.read().as_ref().map(|drawn| drawn.asked) != Some(asked)
    };
    let geometry = shown
        .as_ref()
        .map_or_else(|| Rc::new(Geometry::default()), |shown| shown.geometry.clone());
    let size = geometry.size;
    // Last pressed by a finger or a pencil, not a mouse.
    let mut touched = use_signal(|| false);
    // The finger has come up since: what's around the page may move for it
    // now, not from under it.
    let mut lifted = use_signal(|| false);
    let _ = moved();
    let status = match (refused.read().clone(), &problem) {
        (Some(why), _) => why,
        // Nothing written yet isn't something that doesn't read.
        (None, Some(why)) if text.trim().is_empty() => why.clone(),
        (None, Some(why)) => format!("Doesn't read: {why}"),
        (None, None) if touched() => touch::without_keys(&ChartTool::status(&tools.context.borrow())),
        (None, None) => ChartTool::status(&tools.context.borrow()),
    };
    let (input, selected) = {
        let context = tools.context.borrow();
        (context.input.mode(), context.editing.selected)
    };
    let mode = input.name();
    // The note under the pointer in note input. The moving pointer sets it
    // by itself, the page not drawn again; here, what a key or an edit
    // changed about it.
    let mut shadow = use_signal(|| None::<shadow::Shadow>);
    // The box being dragged, moved by the pointer alone as the shadow is.
    let mut lasso = use_signal(|| None::<Rect>);
    // The page by finger (`touch`): how near it is, what a finger holds, and
    // where the page's corner was in the window when it came down.
    let pinched = use_signal(|| None::<f64>);
    let scroll_to = use_signal(|| None::<(f64, f64)>);
    let loupe = use_signal(|| None::<touch::drawn::Loupe>);
    let hand = use_hook(|| Rc::new(Hand::default()));
    // As near as it was pinched, else near enough to put notes by finger
    // where a phone's page is too small to aim at, and back after.
    let entering = input.is_input() && input != Mode::Syntax && touched();
    let wanted = aim.map_or_else(|| entering.then_some(touch::SPACE), |aim| aim.space);
    let unpinched = wanted.and_then(|space| touch::near_enough(&geometry, space)).unwrap_or(1.0);
    // The bar notes go in and the one before it, together in the view.
    let writing = input.is_input().then(|| modes::place(tools.context.borrow().input.state.cursor).0);
    let unpinched = match (writing, pane().map(|(across, _)| across).or(width.map(f64::from))) {
        (Some(bar), Some(across)) if unpinched > 1.0 => {
            touch::two_bars_near(&geometry, bar, across).map_or(unpinched, |most| unpinched.min(most))
        }
        _ => unpinched,
    };
    // How near it was pinched is kept until another chart is opened: that
    // one shows its whole line.
    let mut unpinch = pinched;
    use_effect(use_reactive!(|opened| {
        let _ = opened;
        unpinch.set(None);
    }));
    let section = aim
        .and_then(|aim| aim.section)
        .and_then(|within| touch::section_of(&geometry, within));
    let unpinched = match (section, pane()) {
        (Some(section), Some(view)) => touch::section_near(section, view),
        _ => unpinched,
    };
    let near = pinched().unwrap_or(unpinched);
    let showing = {
        let context = tools.context.borrow();
        context.pointer.and_then(|at| context.shadow(&geometry, at))
    };
    use_effect(use_reactive!(|showing| {
        if *shadow.peek() != showing {
            shadow.set(showing);
        }
    }));
    let state = PageState {
        input: tools.context.borrow().input.state.clone(),
        selected,
        notes: tools.context.borrow().in_common(),
        marked: tools.context.borrow().marked().cloned(),
        status: status.clone(),
        said: refused.read().clone().or_else(|| tools.context.borrow().said.clone()),
        hovered: tools.context.borrow().hovered,
        touched: touched() && lifted(),
        typing: tools.context.borrow().editing.typing.clone(),
        scale: tools.context.borrow().scale(),
        hand: tools.context.borrow().hand(),
        typed: tools.context.borrow().input.typed.clone(),
    };
    use_effect(use_reactive!(|state| {
        if let Some(told) = onstate {
            told.call(state);
        }
    }));
    // The input sidebar, in the width the page leaves (a stand's, editing).
    let editing = input.is_input() || selected != gesture::Selected::Nothing || tools.context.borrow().word.is_some();
    let told = tools.context.borrow().said.is_some();
    let sidebar = match pane() {
        Some((w, _)) if stand && editing && shown.is_some() => {
            Some(w - size.0 - 2.0 * engraving::VIEW_MARGIN).filter(|w| *w >= SIDEBAR_LEAST)
        }
        _ => None,
    };
    let switching = (tools.clone(), geometry.clone());
    let marks = tools.host.borrow().marks(&geometry);
    // What the host says after an input: the edits written (one step), and
    // what the tools draw read again.
    let mut apply = move |commit: Vec<ChartAction>| {
        let last = commit.last().cloned();
        let done = match execute_all {
            Some(all) if commit.len() > 1 => all.call(commit),
            _ => commit.into_iter().try_for_each(|action| execute.call(action)),
        };
        if let (Some(last), Ok(())) = (&last, &done) {
            ear.write().wrote(last);
            *edits.write() += 1;
        }
        refused.set(done.err());
        *moved.write() += 1;
    };
    // What the window's keymap runs here: one action, then as a key's input.
    let running = tools.clone();
    let runner = use_hook(|| Rc::new(RefCell::new(None::<RunAction>)));
    let serving: RunAction = Rc::new(move |action| {
        let commit = {
            let mut context = running.context.borrow_mut();
            let edit = tools::run(&mut context, action);
            edit.into_iter().chain(context.more.drain(..)).collect()
        };
        let mut apply = apply;
        apply(commit);
    });
    // What an app's own panel selects with: the selection set, and what the
    // tools draw read again.
    let choosing = tools.clone();
    let selecting: Select = Rc::new(move |selected| {
        {
            let mut context = choosing.context.borrow_mut();
            if context.editing.selected != selected {
                context.editing = gesture::Editing { selected, typing: None };
                context.pick_bars();
            }
        }
        let mut moved = moved;
        *moved.write() += 1;
    });
    // What the window types into an open field when the page hasn't the keyboard.
    let typing_keys = tools.clone();
    let keying: TypeKey = Rc::new(move |name: &str, held: keys::Held| {
        let action = {
            let mut context = typing_keys.context.borrow_mut();
            let Some(name) = keys::field_key(name, held).filter(|_| context.is_typing()) else {
                return false;
            };
            tools::typed(&mut context, name)
        };
        let mut apply = apply;
        apply(action.into_iter().collect());
        true
    });
    let piano = tools.clone();
    let playing_keys: PlayKey = Rc::new(move |midi, joined| {
        let action = touch::play(&mut piano.context.borrow_mut(), midi, joined);
        let mut apply = apply;
        apply(action.into_iter().collect());
    });
    // Someone else's edit moved the bars: what's held here goes with them.
    let (moving, held) = (tools.clone(), hand.clone());
    let renumber: Renumber = Rc::new(move |now| {
        moving.context.borrow_mut().renumber(now);
        // What a finger holds was picked up on the page before.
        held.held.borrow_mut().take();
        let mut moved = moved;
        *moved.write() += 1;
    });
    if let Some(keys) = &keys {
        keys.serve(&serving, &selecting, &keying, &playing_keys, &renumber, editing);
        *runner.borrow_mut() = Some(serving);
    }
    let leaving = (keys.clone(), runner.clone());
    use_drop(move || {
        if let (Some(keys), Some(run)) = (&leaving.0, leaving.1.borrow().as_ref()) {
            keys.leave(run);
        }
    });
    let window_keys = keys.is_some();
    let over = if input.is_input() { "default" } else { "pointer" };
    let keyed = (tools.clone(), geometry.clone());
    let pressing = (tools.clone(), geometry.clone(), page.clone());
    let hovering = (tools.clone(), geometry.clone());
    let leaving_page = (tools.clone(), ());
    let hinted = hint.and_then(|hint| gesture::rect_of(&geometry, hint));
    // Each other person's selection: their name over its first bar (or
    // beat, or section); what they've selected is drawn in their colour.
    let theirs: Vec<(Rect, Someone)> = others
        .iter()
        .filter_map(|someone| {
            let first = match someone.selected {
                gesture::Selected::Bars { from, to } => gesture::Selected::Bar(from.min(to)),
                selected => selected,
            };
            // Over the chord symbols, for a bar (its box is the staff's).
            let lift = if matches!(first, gesture::Selected::Bar(_)) {
                NAME_OVER_BAR
            } else {
                0.0
            };
            gesture::rect_of(&geometry, first).map(|rect| (Rect { y: rect.y - lift, ..rect }, someone.clone()))
        })
        .collect();
    // A selected section's label, ours and everyone else's, ringed in the
    // selecter's colour.
    let rings: Vec<(Rect, String)> = std::iter::once((selected, None))
        .chain(others.iter().map(|someone| (someone.selected, Some(someone.colour.clone()))))
        .filter_map(|(selection, colour)| match selection {
            gesture::Selected::Section(_) => {
                gesture::rect_of(&geometry, selection).map(|rect| (rect, colour.unwrap_or_else(|| "rgb(0, 120, 215)".to_owned())))
            }
            _ => None,
        })
        .collect();
    // What's selected, ours and everyone else's, drawn again as itself in
    // the selecter's colour: a page's overlay each, made again only when a
    // selection, a colour or the engraving changes.
    // The notes selected, and how far up a drag has them.
    let (picked, dragged) = {
        let context = tools.context.borrow();
        let up = match context.dragging {
            Some(picks::Drag::Notes { by, step }) => f64::from(by) * step,
            _ => 0.0,
        };
        let marked: Vec<String> = context.marked_at(&geometry).into_iter().map(|(id, _)| id).collect();
        let noted = !whole_pages && (context.has_notes() || up != 0.0);
        let picked = context.model.as_ref().filter(|_| noted).map(|model| {
            picks::drawn(&geometry, &model.score, &context.input.state.picks)
                .iter()
                .map(|anchor| anchor.id.to_string())
                .collect::<Vec<_>>()
        });
        // A mark selected is drawn itself, not its bar.
        let picked = picked.or_else(|| (!whole_pages && !marked.is_empty()).then_some(marked));
        (picked, up)
    };
    #[cfg(target_arch = "wasm32")]
    let _ = &picked;
    #[cfg(not(target_arch = "wasm32"))]
    let marked: Vec<Option<Picture>> = match &shown {
        Some(shown) => {
            // Notes selected are drawn themselves, not their beat; a drag
            // draws only them, where it has them.
            let mut noted = picked.is_some();
            // In note input what is selected is the note at the input's place.
            let entered = match tools.context.borrow().input.state.selected {
                Some(at) if input.is_input() && !whole_pages => {
                    let (bar, tick) = modes::place(at);
                    gesture::written_at(&geometry, bar, f64::from(tick))
                }
                _ => picked.unwrap_or_default(),
            };
            noted |= !entered.is_empty();
            let mut wanted: Vec<(gesture::Selected, Option<u16>)> = vec![(
                if whole_pages || noted {
                    gesture::Selected::Nothing
                } else {
                    selected
                },
                None,
            )];
            if dragged == 0.0 {
                wanted.extend(others.iter().map(|someone| (someone.selected, Some(someone.hue))));
            }
            highlights.borrow_mut().of(&shown.engraved, (wanted, entered), |(wanted, entered)| {
                highlighted(&look, &shown.engraved, &geometry, wanted, entered)
            })
        }
        None => Vec::new(),
    };
    #[cfg(target_arch = "wasm32")]
    let marked: Vec<Option<Picture>> = Vec::new();
    // Ours is drawn as itself: the tool's box for it isn't.
    // Pages being read show no selection.
    let marks = if whole_pages || marked.iter().any(Option::is_some) {
        marks
            .into_iter()
            .filter(|(_, mark)| mark.page != "notation.selection" || mark.name == syllables::MARK)
            .collect()
    } else {
        marks
    };
    // Everyone else's pointer, placed on the bar it's over here.
    let pointers: Vec<((f64, f64), Someone)> = others
        .iter()
        .filter_map(|someone| {
            let (bar, across, down) = someone.pointer?;
            let rect = geometry.of_kind("bar").find(|anchor| anchor.num("number") as u32 == bar)?.rect;
            Some(((rect.x + across * rect.w, rect.y + down * rect.h), someone.clone()))
        })
        .collect();
    let pointing = geometry.clone();
    let releasing = (tools.clone(), geometry.clone());
    let doubling = (tools.clone(), geometry.clone());
    let asked_over = (tools.clone(), geometry.clone());
    let marked_up = ink::placed(&annotations, &page, &geometry);
    let marking = (page.clone(), geometry.clone());
    // What the chart opens with, pressed; not while notes are entered or the pen is out.
    let chords = tools.context.borrow().input.state.by_degree == Some(keyflow_lang::edit::Kind::Chords);
    let openings = shown.as_ref().map(|shown| shown.engraved.openings.clone()).unwrap_or_default();
    let title_at = openings
        .iter()
        .find(|(what, _)| *what == engraving::Opening::Title)
        .map(|(_, rect)| *rect);
    let untitled = untitled.zip(title_at);
    let openings = onopening
        .filter(|_| (!input.is_input() || chords) && pen.is_none())
        .map(|told| (told, openings));
    // The bar playing and the beat sounding in it, lit in the playback
    // blue, and where the page scrolls to keep them in view.
    let now = playing::playing(&page, &geometry, playhead);
    let singing = shown
        .as_ref()
        .map(|shown| playing::sung(&page, &shown.engraved.words, playhead))
        .unwrap_or_default();
    let tops: Rc<[f64]> = shown
        .as_ref()
        .map(|shown| shown.engraved.pages.iter().map(|page| page.top).collect())
        .unwrap_or_default();
    let turned_to = if whole_pages {
        playing::page_shown(&page, &geometry, &tops, playhead)
    } else {
        None
    };
    let follow = now.map(|now| match turned_to {
        Some(top) => ((top * near) as i64, 0),
        None => ((now.bar_rect.y * near) as i64, (now.bar_rect.h * near) as i64),
    });
    // A button held on the page: it doesn't scroll away from under a press
    // (which selects, and seeks) or a drag, and what is pressed is in view.
    let held_down = use_hook(|| Rc::new(std::cell::Cell::new(false)));
    // Which page turn is the latest: only it may finish what the browser didn't.
    let turns = use_signal(|| 0_u32);
    let still = held_down.clone();
    use_effect(use_reactive!(|follow| {
        let (Some((y, tall)), Some(data)) = (follow.filter(|_| !still.get()), scroller.peek().clone()) else {
            return;
        };
        spawn(async move {
            if whole_pages {
                turn_to(data, y as f64, turns).await;
                return;
            }
            // A view that can't say how tall it is, or can't scroll, stays where it is.
            let Ok(view) = data.get_client_rect().await else { return };
            let to = brought_in((y as f64, (y + tall) as f64), view.size.height);
            let _ = data
                .scroll(dioxus::html::geometry::PixelsVector2D::new(0.0, to), ScrollBehavior::Instant)
                .await;
        });
    }));
    // Where the editing is (the note input's cursor, else the selection),
    // kept in view as it moves: the page goes only when it's off it, or
    // when it has just come nearer or gone back.
    // A section shown goes whole where it fits, else what's selected in it.
    let whole_section = section.filter(|section| pane().is_some_and(|(_, tall)| section.h * near <= tall));
    let editing_at: Option<[i64; 3]> = {
        let context = tools.context.borrow();
        let target = if whole_section.is_some() {
            whole_section
        } else if context.input.mode().is_input() {
            let (bar, tick) = modes::place(context.input.state.cursor);
            touch::tick_at(&geometry, bar, tick)
        } else {
            match selected {
                gesture::Selected::Bars { from, .. } => gesture::rect_of(&geometry, gesture::Selected::Bar(from)),
                gesture::Selected::Beat { bar, beat } => touch::beat_at(&geometry, bar, beat),
                other => gesture::rect_of(&geometry, other),
            }
        };
        target.map(|rect| [rect.x, rect.y, rect.y + rect.h].map(|edge| (edge * near) as i64))
    };
    // A chord written, the caret on the next bar: the chord stays in sight.
    let behind = match selected {
        gesture::Selected::Beat { bar, .. } if !input.is_input() => gesture::rect_of(&geometry, gesture::Selected::Bar(bar)),
        _ => None,
    }
    .map_or(0, |bar| (bar.w * near * 1.12) as i64);
    let written = writing
        .and_then(|bar| touch::being_written(&geometry, bar))
        .or(section.map(|section| (section.x, section.x + section.w)))
        .map(|(left, right)| [left, right].map(|edge| (edge * near) as i64));
    // The view's own size too: a sheet that opens over the page's foot
    // (a phone's palette) must not leave the selection under it.
    let view_size = pane().map(|(width, height)| (width.round() as i64, height.round() as i64));
    let still = held_down.clone();
    let nearness = (near * 1000.0).round() as i64;
    let page_wide = size.0.round() as i64;
    let had_near = use_hook(|| Rc::new(std::cell::Cell::new(1000_i64)));
    let pinching = hand.clone();
    use_effect(use_reactive!(|(editing_at, view_size, nearness, behind, written, page_wide)| {
        let _ = view_size;
        let was = had_near.replace(nearness);
        // The fingers hold the page: it goes where they do.
        if still.get() || pinching.pinch.get().is_some() {
            return;
        }
        let nearer = was != nearness;
        if editing_at.is_none() && !nearer {
            return;
        }
        let Some(data) = scroller.peek().clone() else { return };
        spawn(async move {
            let (Ok(offset), Ok(view)) = (data.get_scroll_offset().await, data.get_client_rect().await) else {
                return;
            };
            let near = nearness as f64 / 1000.0;
            let to = editing_at.map(|at| {
                let [left, top, bottom] = at.map(|edge| edge as f64);
                // The page stands in the middle of a view wider than it is.
                let beside = ((view.size.width - page_wide as f64) / 2.0).max(0.0);
                let left = left + beside;
                let whole = written
                    .and_then(|[from, to]| touch::brought_whole((from as f64 + beside, to as f64 + beside), offset.x, view.size.width));
                let across = if let (true, Some(whole)) = (near > 1.0, whole) {
                    whole
                } else if near > 1.0 {
                    touch::brought_across(left, offset.x, view.size.width, nearer, behind as f64)
                } else {
                    0.0
                };
                let seen = !nearer && in_view((top, bottom), offset.y, view.size.height);
                (
                    across,
                    if seen {
                        offset.y
                    } else {
                        brought_in((top, bottom), view.size.height)
                    },
                )
            });
            if !nearer && to.is_some_and(|(x, y)| (x - offset.x).abs() < 1.0 && (y - offset.y).abs() < 1.0) {
                return;
            }
            #[cfg(target_arch = "wasm32")]
            let _ = document::eval(&touch::glide(to, was as f64 / 1000.0, near)).await;
            #[cfg(not(target_arch = "wasm32"))]
            {
                let (x, y) = to.unwrap_or_else(|| {
                    let back = |at, view| touch::gone_back(at, view, was as f64 / 1000.0, near);
                    (back(offset.x, view.size.width), back(offset.y, view.size.height))
                });
                let to = dioxus::html::geometry::PixelsVector2D::new(x, y);
                let _ = data.scroll(to, ScrollBehavior::Instant).await;
            }
        });
    }));
    // Once the page is drawn as near as it's to be: what was between the
    // fingers still is.
    use_effect(move || {
        let _ = pinched();
        let (Some((x, y)), Some(data)) = (scroll_to(), scroller.peek().clone()) else {
            return;
        };
        spawn(async move {
            let _ = data
                .scroll(dioxus::html::geometry::PixelsVector2D::new(x, y), ScrollBehavior::Instant)
                .await;
        });
    });
    let handled = aim.is_none_or(|aim| aim.handles);
    let handles = if touched() && handled && !whole_pages && !reading && pen.is_none() {
        touch::handles(&tools.context.borrow(), &geometry)
    } else {
        None
    };
    let act: Rc<dyn Fn(touch::Said)> = {
        let (tools, geometry, page, hand, held_down) = (tools.clone(), geometry.clone(), page.clone(), hand.clone(), held_down.clone());
        Rc::new(move |said| {
            use touch::Said;
            let (mut apply, mut loupe, mut pinched, mut scroll_to, mut refused, mut moved, mut shadow) =
                (apply, loupe, pinched, scroll_to, refused, moved, shadow);
            let near = pinched.peek().unwrap_or(unpinched);
            let on_page = |at: Point| {
                let from = hand.corner.get();
                Point {
                    x: (at.x - from.0) / near,
                    y: (at.y - from.1) / near,
                }
            };
            // What the finger holds, drawn as it is now, `by` from where it rested.
            let mut draw = |finger: Point, by: Point| {
                let held = hand.held.borrow();
                let Some(held) = held.as_ref() else { return };
                let context = tools.context.borrow();
                let under = held.shadow(&context, &geometry, by, near);
                let word = match held {
                    touch::Held::Chord { from, .. } => context
                        .page
                        .bar(from.0)
                        .and_then(|bar| touch::chord_on(bar, from.1))
                        .unwrap_or_default(),
                    touch::Held::Moving {
                        carried: Some((to, _)), ..
                    } => gesture::position_at(&context.page, to.bar as u32 + 1, to.tick),
                    _ => under.as_ref().map(|note| touch::said_note(&context, note)).unwrap_or_default(),
                };
                let drawn = (under.is_some() || !word.is_empty()).then(|| touch::drawn::Loupe {
                    finger,
                    shadow: under.clone(),
                    to: held.goes_to(&geometry),
                    word,
                });
                drop(context);
                if *shadow.peek() != under {
                    shadow.set(under);
                }
                if *loupe.peek() != drawn {
                    loupe.set(drawn);
                }
            };
            // A tap a little slow is a tap.
            let said = match said {
                Said::Lifted
                    if hand
                        .held
                        .borrow()
                        .as_ref()
                        .is_some_and(|held| held.only_tapped(&tools.context.borrow(), hand.by.get())) =>
                {
                    let (x, y) = hand.finger.get();
                    Said::Tapped(Point { x, y })
                }
                said => said,
            };
            match said {
                Said::Nothing | Said::Wait(_) => {}
                Said::Rested(finger) | Said::Grabbed(_, finger) => {
                    let at = on_page(finger);
                    let held = {
                        let mut context = tools.context.borrow_mut();
                        *hand.before.borrow_mut() = Some((context.editing.clone(), context.input.state.picks.clone()));
                        context.pointer = None;
                        match said {
                            Said::Grabbed(end, _) => touch::Held::grab(&context, end, at),
                            _ => touch::Held::begin(&mut context, &geometry, at, touch::REACH / near),
                        }
                    };
                    let held = held.filter(|held| onchord.is_some() || !matches!(held, touch::Held::Chord { .. }));
                    held_down.set(held.is_some());
                    *hand.held.borrow_mut() = held;
                    hand.finger.set((finger.x, finger.y));
                    hand.by.set((0.0, 0.0));
                    draw(finger, Point { x: 0.0, y: 0.0 });
                    *moved.write() += 1;
                }
                Said::Moved(by) => {
                    let changed = {
                        let mut held = hand.held.borrow_mut();
                        let Some(held) = held.as_mut() else { return };
                        let mut context = tools.context.borrow_mut();
                        let before = (held.clone(), context.editing.clone(), context.input.state.picks.clone());
                        held.moved(&mut context, &geometry, by, near);
                        before != (held.clone(), context.editing.clone(), context.input.state.picks.clone())
                    };
                    let from = hand.finger.get();
                    hand.by.set((by.x, by.y));
                    draw(
                        Point {
                            x: from.0 + by.x,
                            y: from.1 + by.y,
                        },
                        by,
                    );
                    if changed {
                        *moved.write() += 1;
                    }
                }
                Said::Lifted | Said::Dropped => {
                    held_down.set(false);
                    let held = hand.held.borrow_mut().take();
                    let under = shadow.peek().clone();
                    shadow.set(None);
                    loupe.set(None);
                    let (Some(held), Said::Lifted) = (held, said) else {
                        tools.context.borrow_mut().dragging = None;
                        *moved.write() += 1;
                        return;
                    };
                    let made = held.lifted(&mut tools.context.borrow_mut(), under.as_ref());
                    match made {
                        touch::Made::Nothing => *moved.write() += 1,
                        touch::Made::Edit(action) => apply(vec![action]),
                        touch::Made::ChordMoved { from, to } => {
                            let why = onchord.and_then(|onchord| onchord.call([from, to]).err());
                            if why.is_none() {
                                tools.context.borrow_mut().editing = gesture::Editing {
                                    selected: gesture::Selected::Beat { bar: to.0, beat: to.1 },
                                    typing: None,
                                };
                            }
                            refused.set(why);
                            *moved.write() += 1;
                        }
                    }
                }
                // A chart being read has its taps from the browser (`ontap`).
                Said::Tapped(_) if ontap.is_some() => {}
                Said::Tapped(finger) => {
                    // Taken for a rest meanwhile: what that did is undone.
                    let before = hand.before.borrow_mut().take();
                    if hand.held.borrow_mut().take().is_some()
                        && let Some((editing, picks)) = before
                    {
                        let mut context = tools.context.borrow_mut();
                        context.editing = editing;
                        context.input.state.picks = picks;
                        context.dragging = None;
                        held_down.set(false);
                        shadow.set(None);
                        loupe.set(None);
                    }
                    let at = on_page(finger);
                    let at = if input.is_input() {
                        at
                    } else {
                        touch::aimed(&geometry, at, touch::REACH / near)
                    };
                    let held = tool::Held {
                        shift: extending && !input.is_input(),
                        ..tool::Held::default()
                    };
                    let mut commit = tools
                        .host
                        .borrow_mut()
                        .input(
                            &geometry,
                            &Raw::Down {
                                at,
                                held,
                                button: tool::Button::Left,
                                clicks: 1,
                            },
                        )
                        .commit;
                    commit.extend(tools.host.borrow_mut().input(&geometry, &Raw::Up { at, held }).commit);
                    let selected = tools.context.borrow().editing.selected.bar();
                    if let (Some(onseek), Some(bar), false) = (onseek, selected, held.shift || input.is_input())
                        && let Some((start, _)) = page.bar(bar).and_then(|b| b.plays.first())
                    {
                        onseek.call(*start);
                    }
                    apply(commit);
                }
                Said::TappedBy(fingers) => {
                    if let Some(told) = onfingers {
                        told.call(fingers);
                    }
                }
                Said::Pinched { by, from, to } => {
                    let (was, corner, scrolled) = match hand.pinch.get() {
                        Some(began) => began,
                        None => {
                            let began = (near, hand.corner.get(), hand.scrolled.get());
                            hand.pinch.set(Some(began));
                            began
                        }
                    };
                    let now = (was * by).clamp(touch::ZOOM.0, touch::ZOOM.1);
                    // What was between the fingers goes where they go.
                    let on = ((from.x - corner.0) / was, (from.y - corner.1) / was);
                    let to_corner = (to.x - on.0 * now, to.y - on.1 * now);
                    hand.corner.set(to_corner);
                    pinched.set(Some(now));
                    scroll_to.set(Some((
                        (corner.0 + scrolled.0 - to_corner.0).max(0.0),
                        (corner.1 + scrolled.1 - to_corner.1).max(0.0),
                    )));
                }
                Said::PinchEnded => {
                    hand.pinch.set(None);
                    scroll_to.set(None);
                    if near < 1.06 {
                        pinched.set(Some(1.0).filter(|_| unpinched > 1.0));
                    }
                }
            }
        })
    };
    *hand.act.borrow_mut() = Some(act);
    let sideways = if near > 1.0 { "auto" } else { sideways };
    let snaps = if near > 1.0 { "none" } else { snaps };
    // Said at 1 too: a transform left out of the style stays on the element.
    let scaled = if near == 1.0 {
        " transform:none;".to_owned()
    } else {
        format!(" transform:scale({near:.4});")
    };
    // Drawn smaller than it's laid out, it stays in the middle.
    let indent = ((1.0 - near) * f64::from(size.0) / 2.0).max(0.0);
    let (finger_corner, finger_down, finger_moved, finger_up, finger_gone) =
        (hand.clone(), hand.clone(), hand.clone(), hand.clone(), hand.clone());
    // The ink's own while a pen is out.
    let by_finger = pen.is_none();
    let (holding, keeping, moving, letting_go) = (held_down.clone(), held_down.clone(), held_down.clone(), held_down);
    rsx! {
        div {
            "data-engraved-page": "{mode}",
            "data-engraved-drawing": "{drawing}",
            tabindex: 0,
            style: "position:relative; width:100%; height:100%; min-height:0; display:flex; flex-direction:column; outline:none;",
            onmounted: {
                let arming = tools.clone();
                move |event: MountedEvent| {
                    root.set(Some(event.data()));
                    arming.arm();
                    focus();
                }
            },
            onkeydown: move |event: KeyboardEvent| {
                let held = held_of(&event.modifiers());
                let name = crate::keys::named(&event.key().to_string(), &event.code().to_string(), tools::held_of(held)).into_owned();
                // The window's keymap decides every key but a field's typing:
                // it goes on to the window (`WindowKeys`).
                if window_keys && !(keyed.0.context.borrow().is_typing() && crate::keys::field_key(&name, tools::held_of(held)).is_some()) {
                    return;
                }
                let before = keyed.0.state();
                let commit = keyed.0.host.borrow_mut().input(&keyed.1, &Raw::Key { name, held }).commit;
                // A key the chart used stops here; any other (Space to play,
                // the window's own keys) goes on to the window.
                if !commit.is_empty() || keyed.0.state() != before {
                    event.prevent_default();
                    event.stop_propagation();
                }
                apply(commit);
            },
            // Only while it says something: editing (an input mode, something
            // selected), or why an edit was refused or the chart doesn't read.
            // Always there on an editing page, said or not: a line that came
            // and went with a selection moved the page under the pointer
            // (the next press landed a line higher).
            if !reading && !quiet {
                StatusLine {
                    over: line.is_some(),
                    width: pane().map(|(w, _)| w),
                    text: if editing || told || refused.read().is_some() || problem.is_some() {
                        match line.as_ref().unwrap_or(&song) {
                            named if named.is_empty() => status.clone(),
                            named => format!("{named} · {status}"),
                        }
                    } else {
                        line.clone().unwrap_or_else(|| song.clone())
                    },
                }
            }
            touch::drawn::LoupeOver { loupe, shown: Same(shown.clone()) }
            div {
                style: "flex:1 1 0; min-height:0; display:flex; flex-direction:row;",
                onresize: move |event: ResizeEvent| {
                    if let Ok(size) = event.get_content_box_size()
                        && size.width > 0.0
                        && size.height > 0.0
                        && pane.peek().is_none_or(|(w, h)| (w - size.width).abs() >= 1.0 || (h - size.height).abs() >= 1.0)
                    {
                        pane.set(Some((size.width, size.height)));
                    }
                },
            if let Some(width) = sidebar {
                InputSidebar {
                    width,
                    mode: input,
                    status: status.clone(),
                    press: move |wanted: Mode| {
                        let now = switching.0.context.borrow().input.mode();
                        if let Some((name, held)) = mode_key(now, wanted) {
                            let commit = switching.0.host.borrow_mut().input(&switching.1, &Raw::Key { name: name.into(), held }).commit;
                            apply(commit);
                        }
                        focus();
                    },
                }
            }
            div {
                "data-engraved-scroll": "",
                style: "flex:1 1 0; min-width:0; min-height:0; overflow:auto; overflow-x:{sideways}; scroll-snap-type:{snaps}; position:relative;",
                onmounted: move |event: MountedEvent| scroller.set(Some(event.data())),
                if shown.is_none() {
                    div { "data-engraved-page-none": "", style: "padding:16px;", {problem.clone().unwrap_or_default()} }
                }
                div {
                    "data-engraved-sheets": "",
                    "data-engraved-near": "{near:.2}",
                    style: "position:relative; left:{indent}px; margin:{margin}; width:{size.0}px; height:{size.1}px; transform-origin:0 0;{scaled}",
                    if let Some(shown) = &shown {
                        for (n, (sheet, picture)) in shown.engraved.pages.iter().zip(shown.pictures.iter()).enumerate() {
                            Sheet { key: "{sheet_key(n, picture)}", top: sheet.top, width: sheet.width, height: sheet.height, picture: Same(picture.clone()), page: sheet.clone(), n }
                        }
                    }
                    if let Some(shown) = &shown {
                        for (n, (sheet, picture)) in shown.engraved.pages.iter().zip(marked.iter()).enumerate() {
                            if let Some(picture) = picture {
                                Sheet { key: "marked-{sheet_key(n, picture)}", top: sheet.top - dragged, width: sheet.width, height: sheet.height, picture: Same(picture.clone()), page: sheet.clone(), n }
                            }
                        }
                    }
                    if let Some(rect) = hinted {
                        Hint { rect }
                    }
                    for (n, (rect, colour)) in rings.into_iter().enumerate() {
                        Ring { key: "ring-{n}", rect, colour }
                    }
                    for (n, (rect, someone)) in theirs.into_iter().enumerate() {
                        Theirs { key: "{n}", rect, someone }
                    }
                    for (at, someone) in pointers {
                        Pointer { key: "pointer-{someone.name}", at, someone }
                    }
                    if let Some(now) = now {
                        Lit { rect: now.bar_rect }
                        if let Some(beat) = now.beat {
                            Cursor { rect: beat.rect }
                        }
                    }
                    for (n, rect) in singing.into_iter().enumerate() {
                        Sung { key: "sung-{n}", rect }
                    }
                    tool_host::Marks { marks }
                    ShadowNote { shadow }
                    Lasso { lasso }
                    touch::drawn::ChordGoes { loupe }
                    if let Some(at) = handles {
                        touch::drawn::Handles { at, zoom: near }
                    }
                    // What scripts find a thing by; the pointer passes through.
                    if let Some(shown) = &shown {
                        for (n, on_page) in shown.anchors.iter().enumerate() {
                            Anchors { key: "anchors-{n}", anchors: on_page.clone() }
                        }
                    }
                    // One layer over the page takes every press and release
                    // and hands them to the tool host, which asks the
                    // published geometry what is under them.
                    div {
                        "data-engraved-press": "",
                        style: "position:absolute; left:0; top:0; width:100%; height:100%; cursor:{over}; touch-action:pan-x pan-y; -webkit-touch-callout:none; -webkit-user-select:none; user-select:none;",
                        onpointerdown: move |event: PointerEvent| {
                            let by_mouse = event.pointer_type() == "mouse";
                            if *touched.peek() == by_mouse {
                                touched.set(!by_mouse);
                                lifted.set(false);
                            }
                            let (client, on, near) = (event.client_coordinates(), event.element_coordinates(), pinched.peek().unwrap_or(unpinched));
                            finger_corner.corner.set((client.x - on.x * near, client.y - on.y * near));
                        },
                        ontouchstart: move |event: TouchEvent| {
                            if !by_finger {
                                return;
                            }
                            let down = touch::points(&event);
                            if let Some(data) = scroller.peek().clone() {
                                let hand = finger_down.clone();
                                spawn(async move {
                                    if let Ok(offset) = data.get_scroll_offset().await {
                                        hand.scrolled.set((offset.x, offset.y));
                                    }
                                });
                            }
                            let near = pinched.peek().unwrap_or(unpinched);
                            let corner = finger_down.corner.get();
                            let handle = down.first().and_then(|at| touch::handle_at(handles, Point { x: (at.x - corner.0) / near, y: (at.y - corner.1) / near }, near));
                            let said = finger_down.fingers.borrow_mut().down(&down, finger_down.now(), handle);
                            if finger_down.fingers.borrow().are_ours() {
                                event.prevent_default();
                            }
                            // A chart being read isn't edited by resting on it.
                            if let (touch::Said::Wait(turn), None) = (said, ontap) {
                                let hand = finger_down.clone();
                                spawn(async move {
                                    touch::rest().await;
                                    let said = hand.fingers.borrow_mut().rested(turn);
                                    hand.act(said);
                                });
                            }
                            finger_down.act(said);
                        },
                        ontouchmove: move |event: TouchEvent| {
                            if !by_finger {
                                return;
                            }
                            let said = finger_moved.fingers.borrow_mut().moved(&touch::points(&event), finger_moved.now());
                            if finger_moved.fingers.borrow().are_ours() {
                                event.prevent_default();
                            }
                            finger_moved.act(said);
                        },
                        ontouchend: move |event: TouchEvent| {
                            if !by_finger {
                                return;
                            }
                            let ours = finger_up.fingers.borrow().are_ours();
                            let said = finger_up.fingers.borrow_mut().up(event.touches().len(), finger_up.now());
                            // No click made of it: it was done here.
                            if ours || (matches!(said, touch::Said::Tapped(_)) && ontap.is_none()) {
                                event.prevent_default();
                                focus();
                            }
                            finger_up.act(said);
                            if !*lifted.peek() {
                                lifted.set(true);
                            }
                        },
                        ontouchcancel: move |_| {
                            let said = finger_gone.fingers.borrow_mut().cancelled();
                            finger_gone.act(said);
                            if !*lifted.peek() {
                                lifted.set(true);
                            }
                        },
                        // A right click takes a note away in note input: no
                        // menu over it. Elsewhere the window's, on what's there.
                        // A finger that rests holds what it's on: no menu.
                        oncontextmenu: move |event: MouseEvent| {
                            if input.is_input() || onmenu.is_some() || *touched.peek() {
                                event.prevent_default();
                            }
                            let Some(onmenu) = onmenu.filter(|_| !input.is_input() && !*touched.peek()) else { return };
                            event.stop_propagation();
                            // Held while it's selected, as a press is: the
                            // page doesn't scroll away from under the menu.
                            keeping.set(true);
                            let let_go = keeping.clone();
                            spawn(async move {
                                futures_timer::Delay::new(std::time::Duration::from_millis(300)).await;
                                let_go.set(false);
                            });
                            let (c, client) = (event.element_coordinates(), event.client_coordinates());
                            apply(crate::menu::select_under(&asked_over.0, &asked_over.1, Point { x: c.x, y: c.y }));
                            let on_a_bar = asked_over.0.context.borrow().editing.selected.bar().is_some();
                            if on_a_bar {
                                onmenu.call((client.x, client.y));
                            }
                        },
                        onmousedown: move |event: MouseEvent| {
                            // A press on the chart is the chart's (the window's mouse map doesn't see it).
                            event.stop_propagation();
                            if ontap.is_some() {
                                return;
                            }
                            // A right press is the menu's (`oncontextmenu`).
                            if onmenu.is_some() && !input.is_input() && button_of(&event) == tool::Button::Right {
                                focus();
                                return;
                            }
                            holding.set(true);
                            pressing.0.arm();
                            focus();
                            let c = event.element_coordinates();
                            let (at, held) = (Point { x: c.x, y: c.y }, held_of(&event.modifiers()));
                            let struck = heard::pressed(&pressing.0.context.borrow(), &pressing.1, at);
                            if let (Some(struck), Some(onstrike), tool::Button::Left) = (struck, onstrike, button_of(&event)) {
                                onstrike.call(struck);
                            }
                            let effects = pressing.0.host.borrow_mut().input(&pressing.1, &Raw::Down { at, held, button: button_of(&event), clicks: 1 });
                            // A pressed bar: the song goes there (the Music Stand).
                            let selected = pressing.0.context.borrow().editing.selected.bar();
                            if let (Some(onseek), Some(bar), false) = (onseek, selected, held.shift || input.is_input())
                                && let Some((start, _)) = pressing.2.bar(bar).and_then(|b| b.plays.first())
                            {
                                onseek.call(*start);
                            }
                            apply(effects.commit);
                        },
                        onclick: move |event: MouseEvent| {
                            event.stop_propagation();
                            let Some(ontap) = ontap else { return };
                            let across = event.element_coordinates().x / size.0.max(1.0);
                            let forward = across > 1.0 - TURNS_WITHIN;
                            if !(forward || across < TURNS_WITHIN) {
                                ontap.call(());
                                return;
                            }
                            let (tops, scroller) = (tops.clone(), scroller.peek().clone());
                            spawn(async move {
                                let Some(data) = scroller else { return };
                                let Ok(offset) = data.get_scroll_offset().await else { return };
                                match turned(&tops, offset.y / near, forward) {
                                    Some(top) => turn_to(data, top * near, turns).await,
                                    // No page that way: a tap like any other.
                                    None => ontap.call(()),
                                }
                            });
                        },
                        // Over something: what it is, told (`PageState::hovered`).
                        onmousemove: move |event: MouseEvent| {
                            let c = event.element_coordinates();
                            if let Some(onpoint) = onpoint {
                                onpoint.call(gesture::pointer_at(&pointing, Point { x: c.x, y: c.y }));
                            }
                            let drawn = |context: &Context| {
                                let by = match context.dragging {
                                    Some(picks::Drag::Notes { by, .. }) => (by, None),
                                    Some(picks::Drag::Carry { to, copy, .. }) => (0, Some((to, copy))),
                                    _ => (0, None),
                                };
                                (context.hovered, by, context.input.state.picks.clone())
                            };
                            let before = drawn(&hovering.0.context.borrow());
                            let (at, held) = (Point { x: c.x, y: c.y }, held_of(&event.modifiers()));
                            if event.held_buttons().is_empty() {
                                moving.set(false);
                            }
                            // Let go off the page: the drag ended there.
                            let let_go = event.held_buttons().is_empty() && hovering.0.context.borrow().dragging.is_some();
                            let effects = hovering.0.host.borrow_mut().input(&hovering.1, &if let_go { Raw::Up { at, held } } else { Raw::Move { at, held } });
                            if !effects.commit.is_empty() {
                                apply(effects.commit);
                            }
                            let boxed = match hovering.0.context.borrow().dragging {
                                Some(picks::Drag::Box(rect) | picks::Drag::Carry { line: rect, .. }) => Some(rect),
                                _ => None,
                            };
                            if *lasso.peek() != boxed {
                                lasso.set(boxed);
                            }
                            let (now, under) = {
                                let mut context = hovering.0.context.borrow_mut();
                                context.pointer = Some(at);
                                (drawn(&context), context.shadow(&hovering.1, at))
                            };
                            // Set only as it lands somewhere else.
                            if *shadow.peek() != under {
                                shadow.set(under);
                            }
                            if now != before {
                                *moved.write() += 1;
                            }
                        },
                        onmouseleave: move |_| {
                            if let Some(onpoint) = onpoint {
                                onpoint.call(None);
                            }
                            if shadow.peek().is_some() {
                                shadow.set(None);
                            }
                            // Let go out there, nothing would take it away; back on the
                            // page with the button held, it is drawn again.
                            if lasso.peek().is_some() {
                                lasso.set(None);
                            }
                            let mut context = leaving_page.0.context.borrow_mut();
                            context.pointer = None;
                            if context.hovered != gesture::Selected::Nothing {
                                context.hovered = gesture::Selected::Nothing;
                                drop(context);
                                *moved.write() += 1;
                            }
                        },
                        // The second press of a double-click: what's there typed again.
                        ondoubleclick: move |event: MouseEvent| {
                            event.stop_propagation();
                            // In note input each of its presses entered its note.
                            if ontap.is_some() || input.is_input() {
                                return;
                            }
                            let c = event.element_coordinates();
                            let (at, held) = (Point { x: c.x, y: c.y }, held_of(&event.modifiers()));
                            let effects = doubling.0.host.borrow_mut().input(&doubling.1, &Raw::Down { at, held, button: button_of(&event), clicks: 2 });
                            doubling.0.host.borrow_mut().input(&doubling.1, &Raw::Up { at, held });
                            apply(effects.commit);
                        },
                        onmouseup: move |event: MouseEvent| {
                            event.stop_propagation();
                            letting_go.set(false);
                            if ontap.is_some() {
                                return;
                            }
                            let c = event.element_coordinates();
                            if lasso.peek().is_some() {
                                lasso.set(None);
                            }
                            let effects = releasing.0.host.borrow_mut().input(&releasing.1, &Raw::Up { at: Point { x: c.x, y: c.y }, held: held_of(&event.modifiers()) });
                            apply(effects.commit);
                        },
                    }
                    if let Some((words, rect)) = untitled {
                        Untitled { words, rect }
                    }
                    if let Some((told, openings)) = openings {
                        for (what, rect) in openings.iter().copied() {
                            OpeningPress { key: "{what.name()}", what, rect, told }
                        }
                    }
                    ink::InkLayer {
                        marks: marked_up,
                        size: (geometry.size.0, geometry.size.1),
                        pen,
                        onmark: move |(drawn, words): (Vec<(f64, f64)>, Option<String>)| {
                            let mark = pen.and_then(|pen| ink::mark(&marking.0, &marking.1, pen, &drawn, words.as_deref()));
                            if let (Some(mark), Some(onannotate)) = (mark, onannotate) {
                                onannotate.call(annotations::AnnotationAction::Draw { mark });
                            }
                        },
                        onleft: move |()| focus(),
                        onact: move |action| {
                            if let Some(onannotate) = onannotate {
                                onannotate.call(action);
                            }
                        },
                    }
                }
            }
            }
        }
    }
}

impl PartialEq for Same<Option<Shown>> {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Arc::ptr_eq(&a.engraved, &b.engraved),
            (a, b) => a.is_none() && b.is_none(),
        }
    }
}

/// The hand on the page, between one touch and the next (`touch`).
#[derive(Default)]
struct Hand {
    fingers: RefCell<touch::Fingers>,
    held: RefCell<Option<touch::Held>>,
    /// What was selected before the finger held anything.
    before: RefCell<Option<(gesture::Editing, Vec<keyflow_lang::edit::Pick>)>>,
    /// The page's corner in the window, as the last finger came down.
    corner: std::cell::Cell<(f64, f64)>,
    /// How far the view was scrolled then.
    scrolled: std::cell::Cell<(f64, f64)>,
    /// Where the finger that holds something rested, and how far it has gone.
    finger: std::cell::Cell<(f64, f64)>,
    by: std::cell::Cell<(f64, f64)>,
    /// How near the page was, its corner and the scroll as a pinch began.
    pinch: std::cell::Cell<Option<(f64, (f64, f64), (f64, f64))>>,
    /// What does what the fingers say, on the page as it's drawn now.
    act: RefCell<Option<Rc<dyn Fn(touch::Said)>>>,
    since: std::cell::OnceCell<web_time::Instant>,
}

impl Hand {
    fn act(&self, said: touch::Said) {
        let act = self.act.borrow().clone();
        if let Some(act) = act {
            act(said);
        }
    }

    /// When the event being handled was made, milliseconds, to tell a tap from
    /// a rest: else now.
    fn now(&self) -> f64 {
        if let Some(made) = touch::made_at() {
            return made;
        }
        self.since.get_or_init(web_time::Instant::now).elapsed().as_secs_f64() * 1000.0
    }
}

/// Whether what's between `top` and `bottom` is seen in a view `height` tall
/// scrolled to `at`, with room over it for its chord symbols: less of it in
/// a view that hasn't much (a phone on its side with a sheet open). A view
/// not laid out yet stays where it is: it's asked again once it has a size.
fn in_view((top, bottom): (f64, f64), at: f64, height: f64) -> bool {
    if height < 1.0 {
        return true;
    }
    let spare = (height - (bottom - top)).max(0.0);
    top - (spare / 3.0).min(60.0) >= at && bottom + (spare / 3.0).min(40.0) <= at + height
}

/// Where a view `height` tall scrolls to show what's between `top` and
/// `bottom`: a little under its top, or in the middle of a short one.
fn brought_in((top, bottom): (f64, f64), height: f64) -> f64 {
    let spare = (height - (bottom - top)).max(0.0);
    (top - (spare / 2.0).min(120.0)).max(0.0)
}

/// How long the browser has to start moving to a page, milliseconds.
const TURN_STARTS_WITHIN: u64 = 400;

/// Turns to the page at `top`, moving there. A busy device's browser may
/// never draw the movement and stay where it was (seen in Chrome, one tap in
/// ten under heavy load): not moved by then, the page is simply shown.
async fn turn_to(data: Rc<MountedData>, top: f64, mut turns: Signal<u32>) {
    let to = dioxus::html::geometry::PixelsVector2D::new(0.0, top);
    let turn = turns.peek().wrapping_add(1);
    turns.set(turn);
    // A view that can't say where it is, or can't scroll, stays where it is.
    let Ok(from) = data.get_scroll_offset().await else { return };
    if data.scroll(to, ScrollBehavior::Smooth).await.is_err() {
        return;
    }
    futures_timer::Delay::new(std::time::Duration::from_millis(TURN_STARTS_WITHIN)).await;
    let Ok(now) = data.get_scroll_offset().await else { return };
    if *turns.peek() == turn && stalled(from.y, now.y, top) {
        let _ = data.scroll(to, ScrollBehavior::Instant).await;
    }
}

/// Whether a view asked to go from `from` to `top` hasn't set out, `now`
/// where it is.
fn stalled(from: f64, now: f64, top: f64) -> bool {
    const STILL: f64 = 4.0;
    (now - from).abs() < STILL && (top - now).abs() >= STILL
}

/// How near an edge a tap turns the page, of the page's width.
const TURNS_WITHIN: f64 = 0.2;

/// Where to scroll to turn the page, from `at` over pages whose tops are
/// `tops`: the next one's top, or back to this one's when part way down it,
/// else the one before's. None: no page that way.
fn turned(tops: &[f64], at: f64, forward: bool) -> Option<f64> {
    // A browser's offsets are rounded, and stop within the page's margin.
    const NEAR: f64 = 12.0;
    if forward {
        tops.iter().copied().find(|top| *top > at + NEAR)
    } else {
        tops.iter().rev().copied().find(|top| *top < at - NEAR)
    }
}

/// The narrowest the input sidebar is drawn, pixels: narrower, the page's
/// margin is left as it is.
const SIDEBAR_LEAST: f64 = 140.0;

/// The input modes, in the sidebar's order: what scripts find each button
/// by, and what it says.
const MODES: [(Mode, &str, &str); 4] = [
    (Mode::Normal, "normal", "Normal · Esc"),
    (Mode::NoteName, "note-name", "Note name · N"),
    (Mode::Duration, "duration", "Duration · Shift+N"),
    (Mode::Syntax, "syntax", "Syntax · Ctrl+T"),
];

/// The key that takes the chart from mode `now` to `wanted`: each input
/// mode's own key, which toggles it (so back to Normal is the key of the
/// mode it's in). None: there already.
fn mode_key(now: Mode, wanted: Mode) -> Option<(&'static str, tool::Held)> {
    let toggled = if wanted == Mode::Normal { now } else { wanted };
    if now == wanted {
        return None;
    }
    let held = tool::Held::default();
    match toggled {
        Mode::Normal => None,
        Mode::NoteName => Some(("n", held)),
        Mode::Duration => Some(("N", tool::Held { shift: true, ..held })),
        Mode::Syntax => Some(("t", tool::Held { ctrl: true, ..held })),
    }
}

/// The input sidebar (a music stand's, while editing): the input modes,
/// the one on lit, each a press away (the same keys the chart takes), and
/// where the selection is or what's being typed.
#[component]
fn InputSidebar(width: f64, mode: Mode, status: String, press: EventHandler<Mode>) -> Element {
    let look = ::theme::current::use_look();
    let (ground, rule, ink, faint, accent) = (
        look.chrome.surface_sunken.css(),
        look.chrome.border.css(),
        look.chrome.text_bright.css(),
        look.chrome.text_faint.css(),
        look.chrome.accent.css(),
    );
    rsx! {
        div {
            "data-input-sidebar": "{mode.name()}",
            style: "flex:0 0 {width}px; width:{width}px; box-sizing:border-box; padding:12px; display:flex; flex-direction:column; gap:6px; \
                    background:{ground}; border-right:1px solid {rule}; color:{ink}; font-size:13px; overflow:hidden;",
            div { style: "font-size:11px; font-weight:700; letter-spacing:1px; text-transform:uppercase; color:{faint}; margin-bottom:4px;", "Input" }
            for (each, slug, label, lit) in MODES.map(|(each, slug, label)| (each, slug, label, if each == mode { accent.clone() } else { "transparent".to_owned() })) {
                div {
                    key: "{slug}",
                    "data-input-mode": "{slug}",
                    "data-lit": "{each == mode}",
                    style: "padding:8px 10px; border-radius:6px; cursor:pointer; border:1px solid {rule}; background:{lit};",
                    onmousedown: move |event: MouseEvent| {
                        event.stop_propagation();
                        press.call(each);
                    },
                    "{label}"
                }
            }
            div { style: "margin-top:8px; color:{faint}; font-size:12px; line-height:1.4;", "{status}" }
        }
    }
}

/// The anchors scripts find things by.
fn pressable(geometry: &Geometry) -> Vec<Anchor> {
    PRESSABLE.iter().flat_map(|kind| geometry.of_kind(kind).cloned()).collect()
}

thread_local! {
    // layout:allow(static) a count of page pictures placed on this thread, what a test reads to see a render placed none again
    static PAGES_PLACED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many page pictures the chart view has placed on this thread (the
/// window's): a render for the playhead places none, and none is painted
/// here at all (`pictures` paints them on its own thread).
pub fn pages_placed() -> u64 {
    PAGES_PLACED.with(std::cell::Cell::get)
}

/// What the view asked the drawer last, and how many asks it has made.
#[derive(Default)]
struct Asking {
    asked: u64,
    last: Option<Ask>,
}

impl Asking {
    /// `text` at `revision`, fitted, in `look`, asked of `drawer` unless it's
    /// what was asked last (a render for the playhead asks nothing).
    fn ask(&mut self, drawer: &Drawer, song: &str, text: &str, revision: u64, fit: Fit, look: &Arc<Look>) {
        if let Some(last) = &self.last
            && *last.song == *song
            && last.revision == revision
            && last.fit == fit
            && *last.text == *text
            && (Arc::ptr_eq(&last.look, look) || *last.look == **look)
        {
            return;
        }
        let ask = Ask {
            song: Arc::from(song),
            text: Arc::from(text),
            revision,
            fit,
            look: look.clone(),
        };
        self.asked += 1;
        self.last = Some(ask.clone());
        drawer.ask(self.asked, ask);
    }
}

/// A finished drawing as the view places it: the engraving, each page's
/// picture, the geometry and the anchors scripts find.
#[derive(Clone)]
struct Shown {
    /// The song it's the chart of.
    song: String,
    engraved: Arc<Engraved>,
    pictures: Arc<[Picture]>,
    geometry: Rc<Geometry>,
    /// Each page's own, so an edit places again only its page's.
    anchors: Rc<[Rc<[Found]>]>,
}

impl Shown {
    fn of(song: &str, engraved: &Arc<Engraved>, pictures: &Arc<[Picture]>, page: &ChartPage) -> Shown {
        let mut anchors = vec![Vec::new(); engraved.pages.len().max(1)];
        for anchor in pressable(&engraved.geometry) {
            let on = engraved.pages.iter().rposition(|page| page.top <= anchor.rect.y).unwrap_or(0);
            anchors[on].push(Found::of(anchor, page));
        }
        let anchors = anchors.into_iter().map(Rc::from).collect();
        Shown {
            song: song.to_owned(),
            engraved: engraved.clone(),
            pictures: pictures.clone(),
            geometry: Rc::new(engraved.geometry.clone()),
            anchors,
        }
    }
}

/// A shared value compared by identity: the same one, nothing to do.
#[derive(Clone)]
struct Same<T>(T);

impl<T: ?Sized> PartialEq for Same<Rc<T>> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl<T: ?Sized> PartialEq for Same<Arc<T>> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// An anchor as scripts find it: its data attributes, and what the
/// accessibility tree calls it.
#[derive(Debug, Clone)]
struct Found {
    anchor: Anchor,
    bar: String,
    beat: String,
    section: String,
    name: String,
    spoken: String,
}

/// The same to whoever finds it: what the anchor holds besides (its place in
/// the text, which moves with every key typed before it) isn't shown.
impl PartialEq for Found {
    fn eq(&self, other: &Self) -> bool {
        self.anchor.id == other.anchor.id
            && self.anchor.kind == other.anchor.kind
            && self.anchor.rect == other.anchor.rect
            && (&self.bar, &self.beat, &self.section) == (&other.bar, &other.beat, &other.section)
            && (&self.name, &self.spoken) == (&other.name, &other.spoken)
    }
}

impl Found {
    fn of(anchor: Anchor, page: &ChartPage) -> Found {
        let name = if anchor.kind == "section" {
            page.sections
                .get((anchor.num("section") as usize).wrapping_sub(1))
                .map_or(String::new(), |s| s.name.clone())
        } else {
            String::new()
        };
        let (bar, beat) = (
            named_number(&anchor, if anchor.kind == "bar" { "number" } else { "bar" }),
            named_number(&anchor, "beat"),
        );
        let spoken = spoken(&anchor, (&bar, &beat), &name);
        Found {
            section: named_number(&anchor, "section"),
            bar,
            beat,
            name,
            spoken,
            anchor,
        }
    }
}

/// What a mark on the page is called for a person (a screen reader, an
/// automation tool finding it by name): `"Bar 5"`, `"Bar 5 beat 2"`,
/// `"Chord Em7, bar 5 beat 2"`, `"Section Verse"`, `"Cue Build, bar 9"`.
/// `bar` and `beat` are its numbers as written (empty when it has none),
/// `section` a section's name.
fn spoken(anchor: &Anchor, (bar, beat): (&str, &str), section: &str) -> String {
    let at = match (bar, beat) {
        ("", _) => String::new(),
        (bar, "") => format!("bar {bar}"),
        (bar, beat) => format!("bar {bar} beat {beat}"),
    };
    let written = anchor.text("written");
    let kind = {
        let mut words = anchor.kind.replace('-', " ");
        if let Some(first) = words.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        words
    };
    match anchor.kind.as_str() {
        "bar" => format!("Bar {bar}"),
        "beat" => format!("Bar {bar} beat {beat}"),
        "section" if !section.is_empty() => format!("Section {section}"),
        "section" => format!("Section {}", named_number(anchor, "section")),
        "measure-number" => format!("Bar number {bar}"),
        _ => [format!("{kind} {written}").trim_end().to_owned(), at]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// What page `n` is told apart by: in a window its picture (a new picture
/// is a new widget); in a browser its place, the page kept and only its
/// changed pieces drawn again.
fn sheet_key(n: usize, picture: &Picture) -> String {
    if cfg!(target_arch = "wasm32") {
        n.to_string()
    } else {
        format!("{n}-{}", Arc::as_ptr(picture) as usize)
    }
}

/// One page's picture, placed: a widget the renderer asks for the page
/// each frame, handed the finished recording (encoded once, on the thread
/// that painted it). A new picture is a new page (the view keys it so).
/// In a browser (no Blitz widgets) page `n` of `engraved` is its own SVG,
/// on a white sheet.
#[component]
fn Sheet(top: f64, width: f64, height: f64, picture: Same<Picture>, page: Arc<engraving::Page>, n: usize) -> Element {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = picture;
        let (x, y, w, h) = page.area;
        PAGES_PLACED.with(|placed| placed.set(placed.get() + 1));
        rsx! {
            div {
                "data-page": "{n}",
                style: "position:absolute; left:0; top:{top}px; width:{width}px; height:{height}px; display:block; pointer-events:none; background:#fff; line-height:0; scroll-snap-align:start; scroll-margin-top:{engraving::COLUMN_MARGIN}px;",
                svg {
                    width: "{width:.2}",
                    height: "{height:.2}",
                    view_box: "{x:.2} {y:.2} {w:.2} {h:.2}",
                    overflow: "hidden",
                    // Each element by its own name: an edit replaces what it
                    // changed and leaves the rest of the page as it is.
                    for piece in &page.pieces {
                        g { key: "{piece.key}", dangerous_inner_html: "{piece.svg}" }
                    }
                }
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (page, n);
        let widget = use_hook(|| {
            PAGES_PLACED.with(|placed| placed.set(placed.get() + 1));
            dioxus_native_dom::CustomWidgetAttr::new(Page(picture.0.clone()))
        });
        rsx! {
            object {
                "data": widget.clone(),
                "data-page": "",
                style: "position:absolute; left:0; top:{top}px; width:{width}px; height:{height}px; display:block; pointer-events:none;",
            }
        }
    }
}

/// A page as Blitz draws it: its recording, by reference.
#[cfg(not(target_arch = "wasm32"))]
struct Page(Picture);

#[cfg(not(target_arch = "wasm32"))]
impl blitz_dom::Widget for Page {
    fn paint(
        &mut self,
        _ctx: &mut dyn anyrender::RenderContext,
        _styles: &blitz_dom::node::ComputedStyles,
        _width: u32,
        _height: u32,
        scale: f64,
    ) -> anyrender::Scene {
        use anyrender::PaintScene as _;
        // Recorded in CSS pixels against the page's box; a widget's scene is
        // in the device's (its layer's texture is the box's physical
        // pixels), so it's scaled: at 1 the same, at a phone's 3 not a
        // third of the width.
        let mut scene = anyrender::Scene::new();
        scene.append_shared(&self.0, kurbo::Affine::scale(scale));
        scene
    }
}

/// The bar playing, lit (`notation.playing`): drawn again only when the
/// bar does.
/// Someone else on the chart: what they've selected, where their pointer
/// is, and their colour.
#[derive(Debug, Clone, PartialEq)]
pub struct Someone {
    pub name: String,
    /// Their colour as CSS (`hsl(…)`), for their name and pointer.
    pub colour: String,
    /// Their hue, 0 to 359: what they've selected is drawn in it.
    pub hue: u16,
    pub selected: gesture::Selected,
    /// Their pointer: the bar it's over and how far across and down it, 0
    /// to 1 (the same place on any screen, at any zoom).
    pub pointer: Option<(u32, f64, f64)>,
}

/// Someone else's selection: their name over it (what they've selected is
/// drawn in their colour on the page).
#[component]
fn Theirs(rect: Rect, someone: Someone) -> Element {
    let colour = &someone.colour;
    rsx! {
        div {
            "data-overlay": "notation-someone",
            "data-someone": "{someone.name}",
            style: "position:absolute; left:{rect.x}px; top:{rect.y - 18.0}px; padding:1px 5px; border-radius:3px 3px 3px 0; \
                    background:{colour}; color:#0B0B0F; font:600 11px system-ui, sans-serif; white-space:nowrap; pointer-events:none;",
            "{someone.name}"
        }
    }
}

/// Someone else's pointer over the chart: an arrow in their colour with
/// their name beside it, as Session draws everyone's pointer.
#[component]
fn Pointer(at: (f64, f64), someone: Someone) -> Element {
    let colour = &someone.colour;
    let (x, y) = at;
    rsx! {
        div {
            "data-overlay": "notation-pointer",
            "data-someone": "{someone.name}",
            style: "position:absolute; left:{x}px; top:{y}px; pointer-events:none;",
            svg {
                width: "14",
                height: "18",
                view_box: "0 0 14 18",
                style: "position:absolute; left:0; top:0; overflow:visible;",
                path { d: "M1 1 L1 15 L5 11 L8 17 L10.5 16 L7.5 10 L13 10 Z", fill: "{colour}", stroke: "#0B0B0F", stroke_width: "1.2", stroke_linejoin: "round" }
            }
            div {
                style: "position:absolute; left:14px; top:14px; padding:1px 5px; border-radius:3px; background:{colour}; color:#0B0B0F; \
                        font:600 11px system-ui, sans-serif; white-space:nowrap;",
                "{someone.name}"
            }
        }
    }
}

/// The box being dragged round notes, in the look's accent.
#[component]
fn Lasso(lasso: Signal<Option<Rect>>) -> Element {
    let look = ::theme::current::use_look();
    let Some(Rect { x, y, w, h }) = lasso() else { return rsx! {} };
    let colour = look.chrome.accent.css();
    rsx! {
        div {
            "data-overlay": "notation-box",
            style: "position:absolute; left:{x}px; top:{y}px; width:{w}px; height:{h}px; pointer-events:none; box-sizing:border-box; border:1px solid {colour};",
            div { style: "width:100%; height:100%; background:{colour}; opacity:0.12;" }
        }
    }
}

/// The note a click enters, drawn where it goes, in the look's accent.
#[component]
fn ShadowNote(shadow: Signal<Option<shadow::Shadow>>) -> Element {
    let look = ::theme::current::use_look();
    let shadow = shadow.read();
    let Some((note, ink)) = shadow.as_ref().and_then(|note| Some((note, note.ink()?))) else {
        return rsx! {};
    };
    let (bar, tick) = modes::place(note.at);
    let Rect { x, y, w, h } = ink.rect;
    let colour = look.chrome.accent.css();
    rsx! {
        div {
            "data-overlay": "notation-shadow",
            "data-bar": "{bar}",
            "data-tick": "{tick}",
            "data-line": "{note.line}",
            style: "position:absolute; left:{x}px; top:{y}px; width:{w}px; height:{h}px; pointer-events:none;",
            svg {
                width: "{w}",
                height: "{h}",
                view_box: "0 0 {w} {h}",
                style: "position:absolute; left:0; top:0; width:{w}px; height:{h}px; overflow:visible;",
                for (n, d) in ink.shapes.into_iter().enumerate() {
                    path { key: "{n}", d, fill: "{colour}" }
                }
            }
        }
    }
}

/// Each selection with its selecter's hue, ours none, and what note input has
/// selected.
type Wanted = (Vec<(gesture::Selected, Option<u16>)>, Vec<String>);

/// Each page's overlay of the selections, and what they were made for.
#[derive(Default)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
struct Highlights {
    /// (Held, so a chart engraved where a dropped one was isn't taken for it.)
    engraved: std::sync::Weak<Engraved>,
    wanted: Wanted,
    pictures: Vec<Option<Picture>>,
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
impl Highlights {
    /// The overlays of `wanted` on `engraved`: the ones before while neither
    /// changed, else `drawn` now.
    fn of(
        &mut self,
        engraved: &Arc<Engraved>,
        wanted: Wanted,
        drawn: impl FnOnce(&Wanted) -> Vec<Option<Picture>>,
    ) -> Vec<Option<Picture>> {
        let on = Arc::downgrade(engraved);
        if !self.engraved.ptr_eq(&on) || self.wanted != wanted {
            self.pictures = drawn(&wanted);
            (self.engraved, self.wanted) = (on, wanted);
        }
        self.pictures.clone()
    }
}

/// How far above a bar's staff someone's name goes: over its chord symbols.
const NAME_OVER_BAR: f64 = 34.0;

/// Our colour for what's selected: the engraver's selection blue.
const OUR_SELECTION: peniko::Color = peniko::Color::from_rgb8(0, 120, 215);

/// Each page's overlay of `wanted` (a selection, and whose: none ours, else
/// the selecter's hue) and of the elements `entered`, ours, every selected
/// element drawn again in its colour.
#[cfg(not(target_arch = "wasm32"))]
fn highlighted(
    look: &Look,
    engraved: &Engraved,
    geometry: &Geometry,
    wanted: &[(gesture::Selected, Option<u16>)],
    entered: &[String],
) -> Vec<Option<Picture>> {
    let mut commands = Vec::new();
    let selections = wanted
        .iter()
        .map(|(selected, hue)| (gesture::elements_of(geometry, *selected), *hue));
    for (ids, hue) in selections.chain([(entered.to_vec(), None)]) {
        if ids.is_empty() {
            continue;
        }
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let colour = hue.map_or(OUR_SELECTION, person_ink);
        if let Some(scene) = engraving::highlight(engraved, &ids, colour) {
            commands.extend(scene.commands);
        }
    }
    if commands.is_empty() {
        return Vec::new();
    }
    let scene = anyrender::Scene {
        commands,
        ..anyrender::Scene::default()
    };
    engraved
        .pages
        .iter()
        .map(|sheet| Some(pictures::overlay(look, sheet, &scene)))
        .collect()
}

/// Someone's colour as ink on paper: their hue, deep enough to read on white.
fn person_ink(hue: u16) -> peniko::Color {
    let (h, s, l) = (f64::from(hue % 360) / 60.0, 0.75, 0.45);
    let c = (1.0 - (2.0 * l - 1.0_f64).abs()) * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let byte = |v: f64| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    peniko::Color::from_rgb8(byte(r), byte(g), byte(b))
}

/// A selected section's label, ringed in the selecter's colour.
#[component]
fn Ring(rect: Rect, colour: String) -> Element {
    rsx! {
        div {
            "data-overlay": "notation-ring",
            style: "position:absolute; left:{rect.x - 3.0}px; top:{rect.y - 3.0}px; width:{rect.w + 6.0}px; height:{rect.h + 6.0}px; \
                    border:2px solid {colour}; border-radius:7px; pointer-events:none;",
        }
    }
}

/// What stands in for the title of a chart with none, where it goes.
#[component]
fn Untitled(words: String, rect: Rect) -> Element {
    rsx! {
        div {
            "data-untitled": "",
            style: "position:absolute; left:{rect.x}px; top:{rect.y}px; width:{rect.w}px; height:{rect.h}px; display:flex; align-items:center; justify-content:center; \
                    font-size:{rect.h * 0.8}px; font-weight:700; line-height:1; color:rgba(0, 0, 0, 0.32); white-space:nowrap; pointer-events:none;",
            "{words}"
        }
    }
}

/// Something the chart opens with, pressed to be changed.
#[component]
fn OpeningPress(what: engraving::Opening, rect: Rect, told: EventHandler<engraving::Opening>) -> Element {
    // A little over its ink, for a finger.
    const ROUND: f64 = 4.0;
    rsx! {
        div {
            "data-opening": "{what.name()}",
            role: "button",
            aria_label: "Change the {what.name()}",
            style: "position:absolute; left:{rect.x - ROUND}px; top:{rect.y - ROUND}px; width:{rect.w + 2.0 * ROUND}px; height:{rect.h + 2.0 * ROUND}px; \
                    border-radius:4px; cursor:pointer; touch-action:pan-x pan-y;",
            // Its press is its own, and leaves what's selected alone.
            onmousedown: move |event: MouseEvent| event.stop_propagation(),
            onmouseup: move |event: MouseEvent| event.stop_propagation(),
            onclick: move |event: MouseEvent| {
                event.stop_propagation();
                told.call(what);
            },
        }
    }
}

/// What an app's own panel points at, outlined.
#[component]
fn Hint(rect: Rect) -> Element {
    rsx! {
        div {
            "data-overlay": "notation-hint",
            style: "position:absolute; left:{rect.x - 2.0}px; top:{rect.y - 2.0}px; width:{rect.w + 4.0}px; height:{rect.h + 4.0}px; \
                    border:2px dashed rgba(109, 40, 217, 0.9); border-radius:4px; pointer-events:none;",
        }
    }
}

#[component]
fn Lit(rect: Rect) -> Element {
    let look = ::theme::current::use_look();
    lit(&look, "notation.playing", rect, "playing", BAR_ALPHA)
}

/// The beat sounding, the playback cursor (`notation.beat`): drawn again
/// only when it steps to the next slot.
#[component]
fn Cursor(rect: Rect) -> Element {
    let look = ::theme::current::use_look();
    lit(&look, "notation.beat", rect, "beat", BEAT_ALPHA)
}

/// A word being sung (`notation.word`): drawn again only when the next is.
#[component]
fn Sung(rect: Rect) -> Element {
    let look = ::theme::current::use_look();
    let rect = Rect {
        x: rect.x - 2.0,
        y: rect.y - 1.0,
        w: rect.w + 4.0,
        h: rect.h + 2.0,
    };
    lit(&look, "notation.word", rect, "word", BEAT_ALPHA)
}

/// The playback blue (old Studio's chart cursor), for a look that draws
/// no page for the bar playing or the beat: the paper is white whatever
/// the look, so never the arrangement's play line colour.
const PLAYBACK_BLUE: (u8, u8, u8) = (59, 130, 246);
/// How strongly the bar playing and the beat sounding are washed.
const BAR_ALPHA: f64 = 0.12;
const BEAT_ALPHA: f64 = 0.38;

/// `role` over `rect` as the look draws it, else a plain wash of the
/// playback blue at `alpha` (the same marker scripts find it by).
fn lit(look: &Look, role: &str, rect: Rect, key: &str, alpha: f64) -> Element {
    if look.pages.has(role) {
        return overlay(look, role, rect, &Values::new(), key);
    }
    let (r, g, b) = PLAYBACK_BLUE;
    rsx! {
        div {
            key: "{role}-{key}",
            "data-overlay": role.replace('.', "-"),
            style: "position:absolute; left:{rect.x}px; top:{rect.y}px; width:{rect.w}px; height:{rect.h}px; pointer-events:none; background:rgba({r},{g},{b},{alpha});",
        }
    }
}

/// The status line, drawn again only when what it says changes. `over` the
/// page, it takes no room (so nothing moves as it comes and goes), lets every
/// press through, and isn't there while it says nothing; what doesn't fit the
/// page's `width` goes on to the next line.
#[component]
fn StatusLine(text: String, over: bool, width: Option<f64>) -> Element {
    let look = ::theme::current::use_look();
    if !over {
        return status_line(&look, &text);
    }
    if text.is_empty() {
        return rsx! {};
    }
    rsx! {
        div { style: "position:absolute; left:0; right:0; top:0; z-index:2; overflow:hidden; pointer-events:none;",
            for line in status_lines(&text, width) {
                {status_line(&look, &line)}
            }
        }
    }
}

/// A letter's width in the status line, pixels: a little over what its 11 px
/// letters take on average.
const STATUS_LETTER: f64 = 6.2;

/// `text` broken between words into lines that fit `width` pixels.
fn status_lines(text: &str, width: Option<f64>) -> Vec<String> {
    let room = width.map_or(usize::MAX, |width| ((width - 20.0) / STATUS_LETTER).max(16.0) as usize);
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().expect("one line at least");
        if line.is_empty() {
            line.push_str(word);
        } else if line.chars().count() + 1 + word.chars().count() <= room {
            line.push(' ');
            line.push_str(word);
        } else {
            lines.push(word.to_owned());
        }
    }
    lines
}

/// The anchors scripts find things by, placed: the same list, nothing done;
/// each a button the accessibility tree names ([`spoken`]).
#[component]
fn Anchors(anchors: Rc<[Found]>) -> Element {
    rsx! {
        for found in anchors.iter() {
            div {
                key: "{found.anchor.id}",
                "data-anchor": "{found.anchor.id}",
                "data-kind": "{found.anchor.kind}",
                "data-bar": "{found.bar}",
                "data-beat": "{found.beat}",
                "data-section": "{found.section}",
                "data-name": "{found.name}",
                // What it is to the accessibility tree: a press lands on it.
                role: "button",
                aria_label: "{found.spoken}",
                style: "position:absolute; left:{found.anchor.rect.x}px; top:{found.anchor.rect.y}px; width:{found.anchor.rect.w}px; height:{found.anchor.rect.h}px; pointer-events:none;",
            }
        }
    }
}

/// The button a press was, as the tool interface has it.
fn button_of(event: &MouseEvent) -> tool::Button {
    use dioxus::html::input_data::MouseButton;
    match event.trigger_button() {
        Some(MouseButton::Secondary) => tool::Button::Right,
        Some(MouseButton::Auxiliary) => tool::Button::Middle,
        Some(MouseButton::Fourth) => tool::Button::Back,
        Some(MouseButton::Fifth) => tool::Button::Forward,
        Some(MouseButton::Primary | MouseButton::Unknown) | None => tool::Button::Left,
    }
}

/// The keys held, as the tool interface has them.
fn held_of(modifiers: &Modifiers) -> tool::Held {
    tool::Held {
        shift: modifiers.shift(),
        ctrl: modifiers.ctrl(),
        alt: modifiers.alt(),
        meta: modifiers.meta(),
    }
}

/// An anchor's number field as a data attribute: `3`, `2.5`, or nothing.
fn named_number(anchor: &Anchor, name: &str) -> String {
    let n = anchor.num(name);
    match n {
        n if n <= 0.0 => String::new(),
        n if n.fract().abs() < 1e-6 => format!("{}", n as i64),
        n => format!("{n:.2}").trim_end_matches('0').to_owned(),
    }
}

/// A page of the look over `rect` (the pointer passing through).
fn overlay(look: &Look, role: &str, rect: Rect, values: &Values, key: &str) -> Element {
    let Some(drawn) = look
        .pages
        .draw(role, (rect.w, rect.h), values, key, look.chrome.text, &mut |_, _| {})
    else {
        return rsx! {};
    };
    rsx! {
        div {
            key: "{role}-{key}",
            "data-overlay": role.replace('.', "-"),
            style: "position:absolute; left:{rect.x}px; top:{rect.y}px; width:{rect.w}px; height:{rect.h}px; line-height:0; pointer-events:none;",
            dangerous_inner_html: "{drawn.svg}",
        }
    }
}

/// The status line (`notation.status`): where the selection is, what is
/// being typed, or why an edit was refused.
fn status_line(look: &Look, text: &str) -> Element {
    let drawn = look.pages.draw(
        "notation.status",
        (1600.0, STATUS_H),
        &Values::new().text("status.text", text),
        "status",
        look.chrome.text,
        &mut |_, _| {},
    );
    rsx! {
        div {
            "data-notation-status": "{text}",
            role: "img",
            aria_label: gesture::in_words(text),
            style: "flex:0 0 auto; height:{STATUS_H}px; overflow:hidden; line-height:0;",
            if let Some(drawn) = drawn {
                div { dangerous_inner_html: "{drawn.svg}" }
            } else {
                div { style: "line-height:{STATUS_H}px; padding:0 8px; font-size:12px;", "{text}" }
            }
        }
    }
}

#[cfg(test)]
mod tests;
