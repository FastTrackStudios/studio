//! The window's state, in context for every part: the chart open, the
//! spaces and their slots, where the page's editing is, and the library.
//! Every button and key goes through [`Keyflow::run`].

use app_frame::slots::Spaces;
use dioxus::prelude::*;
use notation_view::{PageState, WindowKeys};
use project::Project as _;

use crate::actions::{Action, Does, SpaceId};
use crate::chart::OpenChart;
use crate::parts;
use crate::practise::Practice;
use crate::supply::{Opening, Saving, Supply};

/// What doesn't read in the open chart's text, worked out once a change and
/// shared by everything that says it.
#[derive(Clone, Copy)]
pub struct Problems(pub Memo<Vec<crate::chart::Problem>>);

/// A chart the library offers on Home.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub title: String,
    /// Where it came from (a file's path), as Home shows it.
    pub from: String,
    pub text: String,
    /// The song, when it's a session's chart.
    pub song: Option<Box<project::ProjectState>>,
    /// A snippet: a few bars kept to drop into charts (a `.snippet.kf`).
    pub snippet: bool,
    /// Listed but not read: `text` and `song` are empty until the app's
    /// [`Reader`](crate::supply::Reader) reads it, when it's opened. A library
    /// on a disk reads every chart when it lists them and has none of these.
    pub unread: bool,
}

impl Entry {
    /// The chart it opens.
    #[must_use]
    pub fn opened(&self) -> OpenChart {
        let chart = match &self.song {
            Some(song) => OpenChart::of_song(self.title.clone(), (**song).clone()),
            None => OpenChart::new(self.title.clone(), self.text.clone()),
        };
        OpenChart {
            from: self.from.clone(),
            snippet: self.snippet,
            ..chart
        }
    }

    /// The chart it opens on its document `live`: as the document has it
    /// when that was open already, edited since the entry was read.
    #[must_use]
    pub(crate) fn opened_on(&self, live: Option<&crate::live::Live>) -> OpenChart {
        let mut chart = self.opened();
        if let Some(live) = live.filter(|live| live.open_already) {
            chart.follow(&live.project.latest().project);
        }
        chart
    }
}

/// What the window's Copy kept.
#[derive(Debug, Clone, PartialEq)]
pub enum Clip {
    /// Whole bars, in Keyflow's syntax (`C | Am | F G`).
    Bars(String),
    /// Bars' chords, without their melodies.
    Chords(chart_editing::Chords),
}

/// What the window holds, for its parts.
#[derive(Clone, Copy)]
pub struct Keyflow {
    pub chart: Signal<OpenChart>,
    /// Every chart open, a tab each; the one shown is `chart` ([`crate::tabs`]).
    pub tabs: Signal<crate::tabs::Tabs>,
    pub spaces: Signal<Spaces>,
    /// Where the engraved page's editing is: what the toolbar lights.
    pub page: Signal<PageState>,
    /// The `?` sheet, open or not.
    pub help: Signal<bool>,
    /// The field that goes to a bar or section ([`crate::goto`]) is open.
    pub going_to: Signal<bool>,
    /// The chart whose name is being asked for ([`crate::naming`]), if one is.
    pub naming: Signal<Option<crate::naming::Naming>>,
    /// A new chart with nothing entered in it yet: open, but neither listed
    /// nor kept until something is ([`Keyflow::new_chart`]).
    pub(crate) untouched: Signal<Option<Entry>>,
    /// Whether the key to transpose to is being asked ([`crate::transposing`]).
    pub transposing: Signal<bool>,
    /// Whether Home's Paste is open ([`crate::paste`]).
    pub pasting: Signal<bool>,
    /// What is typed in that sheet, kept when it closes unasked.
    pub(crate) paste_draft: Signal<String>,
    /// Where the chart's right-click menu is open, the window's px
    /// ([`crate::menu`]); none: it isn't.
    pub(crate) menu: Signal<Option<(f64, f64)>>,
    /// The window's size as last measured, logical px; none before the
    /// first measure. How it's arranged follows it ([`crate::arrangement`]).
    pub viewport: Signal<Option<(f64, f64)>>,
    /// The sheet over the chart on a phone's arrangement, if one is open.
    pub sheet: Signal<Option<crate::arrangement::Sheet>>,
    /// On a phone, the chart alone on the screen: what a chart opens as, and
    /// what a tap on it goes to and from ([`Keyflow::chart_only`]).
    pub bare: Signal<bool>,
    /// Editing by finger: what the bar at the chart's foot is for.
    pub touch: Signal<crate::touch_edit::Touch>,
    /// The room the chart alone last had, px: the window's width then, and
    /// the height ([`Keyflow::page_height`]).
    pub(crate) stage: Signal<Option<(f64, f64)>>,
    /// Who this window shows the chart for ([`crate::shown`]): kept from
    /// one song to the next.
    pub shown_for: Signal<crate::shown::ShownFor>,
    /// What this window's page leaves out of the chart, kept likewise.
    pub left_out: Signal<crate::shown::LeftOut>,
    /// The Text panel's hints on (off at first: they get in the way).
    pub hints: Signal<bool>,
    /// What plays the chart (the app's piano); none: silent.
    pub player: Signal<Option<crate::playback::Player>>,
    /// Where the playhead is, seconds, while playing; -1 stopped.
    pub playhead: Signal<f64>,
    /// Whose playhead it is, joined to a song someone plays.
    pub follows: Signal<crate::live::Follows>,
    /// Where playing starts again, seconds: where it last stopped, or a
    /// bar pressed while stopped.
    pub resume: Signal<f64>,
    /// Whether a note entered, changed or pressed is heard ([`crate::strike`]).
    pub hear_notes: Signal<bool>,
    /// How loud the chart's piano is beside the song's own tracks: 0 to 1.
    pub mix: Signal<f32>,
    /// Whether the piano is muted, its level kept.
    pub piano_muted: Signal<bool>,
    /// The chart's own marks of the person here ([`crate::annotate`]).
    pub marking: Signal<crate::annotate::Marking>,
    /// What marks are being made with; none: the page is pressed as ever.
    pub pen: Signal<Option<notation_view::ink::Pen>>,
    /// The pen as it was last put away.
    pub last_pen: Signal<notation_view::ink::Pen>,
    /// Whether a phone shows the practise controls over its chart.
    pub practising: Signal<bool>,
    /// How each chart is practised, by where it came from; none: as it is.
    pub practices: Signal<std::collections::HashMap<String, Practice>>,
    /// Whether the chart has a reference recording to mix with.
    pub has_reference: Signal<bool>,
    /// Where the song the player has ends, seconds.
    pub(crate) ends: Signal<f64>,
    /// Whether the chart has a melody to play beside its chords.
    pub has_melody: Signal<bool>,
    /// The tempo the palette's tempo change writes, beats a minute.
    pub tempo_mark: Signal<u32>,
    /// How many bars a section the palette adds has.
    pub section_bars: Signal<u32>,
    /// Bars copied, to paste.
    pub clipboard: Signal<Option<Clip>>,
    /// A selection made here (a section just added) that the page hasn't
    /// said yet: what it says before it catches up is a frame old.
    pub selecting: Signal<Option<notation_view::gesture::Selected>>,
    /// What the last action couldn't do, for the status line.
    pub said: Signal<Option<String>>,
    /// What the last action did that's worth saying (a snippet kept, an
    /// edit that needs a look): news, not a refusal.
    pub note: Signal<Option<String>>,
    pub library: Signal<Vec<Entry>>,
    /// Where the pointer rests in the Text panel's text (a byte), as its
    /// hover last said: what the chart outlines.
    pub text_hover: Signal<Option<usize>>,
    /// The Text panel's buffer: the chart's text, its caret and selection.
    pub editor: Signal<chord_chart_view::view::editor_state::EditorState>,
    /// The text the buffer and the chart last had in common. The buffer
    /// differs from it by what was typed since, the chart by what was
    /// changed elsewhere since: each is given to the other over this, so
    /// neither's older text is ever written over the newer.
    pub(crate) agreed: Signal<String>,
    /// What the text's caret has had selected on the chart, oldest first:
    /// the page says each back a frame or more later, and that is an echo,
    /// not someone pressing the page ([`Keyflow::echoed`]).
    pub(crate) text_picked: Signal<Vec<notation_view::gesture::Selected>>,
    /// Whether the Text panel has the keyboard (its editor writes it; a
    /// press on the page clears it): then only the window's Ctrl and Alt
    /// keys are Keyflow's, every other key is the text's.
    pub text_focused: Signal<bool>,
    /// Counts the charts opened in the window: each opens with its whole line in view.
    pub charts_opened: Signal<u64>,
    /// Counts the presses on the chart while a phone's text is written: its
    /// lines take the keyboard back, on the bar already theirs too.
    pub(crate) text_pressed: Signal<u64>,
    /// Counts the times the page was asked to take the keyboard.
    pub(crate) keys_asked: Signal<u64>,
    /// The page of the chart's text as it last read: what every part
    /// shows while the text is mid-edit and doesn't read.
    pub last_page: Signal<chart::ChartPage>,
    /// The chart's text, told when it changes (to save it).
    pub saved: Option<EventHandler<OpenChart>>,
    /// What the app supplies besides the charts: how a listed song is read,
    /// where a new chart goes, what Home says of the library.
    pub supply: Signal<Option<Supply>>,
    /// A listed song being read to open, or one that couldn't be.
    pub opening: Signal<Opening>,
    /// Asked for while another was being read: the last one, opened in its place.
    pub(crate) wanted: Signal<Option<Entry>>,
    /// Whether the open chart's changes are kept (the app tells it as it writes).
    pub saving: Signal<Saving>,
    /// What the last Import did: Home says it ([`crate::import`]).
    pub imports: Signal<crate::import::Imports>,
    /// The chart's shared document and who else is on it; none: a chart
    /// edited here alone, with no undo (a test's, a build with no document).
    pub live: Signal<Option<crate::live::Live>>,
    /// Why the chart shown has no document, when the app makes them and
    /// couldn't make this one's.
    pub(crate) without: Signal<Option<String>>,
    /// What makes a chart's [`Live`](crate::live::Live) when it's opened.
    pub opener: Signal<Option<Opener>>,
    /// The document's changes the window has read the chart at.
    pub seen: Signal<u64>,
    /// While typing in the Text panel: when the last key was. The keys of
    /// one burst are one undo.
    pub typing: Signal<Option<web_time::Instant>>,
    /// What the Text panel last had typed in it, not yet made the chart's:
    /// the text shows at once and the chart (its page, its document, its
    /// engraving, its save) follows once the typing pauses, so that a
    /// full-length chart never makes a key wait for the engraver.
    pub(crate) typed: Signal<Option<Typed>>,
    /// The chart changed since the player was last told it: when it first
    /// did, and last ([`Keyflow::settle_heard`]).
    pub(crate) unheard: Signal<Option<(web_time::Instant, web_time::Instant)>>,
    /// Everyone else on the chart, as last heard.
    pub others: Signal<Vec<crate::live::Other>>,
    /// Our pointer over the page, and what of it was last said.
    pub pointer: Signal<Option<session::chart_presence::ChartPointer>>,
    pub pointed: Signal<Option<session::chart_presence::ChartPointer>>,
    keys: Signal<WindowKeys>,
    /// The window's scope, which owns every signal here: what an agent's
    /// command (run from the app's root) is run in.
    pub(crate) scope: dioxus::core::ScopeId,
}

/// Makes a chart's shared document when it's opened (the app's assembly):
/// a chart alone its own, a song's its song's, joined when someone has it open.
#[derive(Clone)]
pub struct Opener(pub std::rc::Rc<Opens>);

/// What makes a chart's document, or says why it couldn't be had.
pub type Opens = dyn Fn(&Entry, crate::live::Start) -> Result<crate::live::Live, String>;

impl Opener {
    /// `entry`'s document; or why there is none.
    pub(crate) fn open(opener: Option<&Opener>, entry: &Entry, start: crate::live::Start) -> (Option<crate::live::Live>, Option<String>) {
        match opener.map(|opener| (opener.0)(entry, start)) {
            Some(Ok(live)) => (Some(live), None),
            Some(Err(why)) => (None, Some(why)),
            None => (None, None),
        }
    }
}

impl PartialEq for Opener {
    fn eq(&self, other: &Opener) -> bool {
        std::rc::Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Text typed in the Text panel and not yet the chart's.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Typed {
    pub(crate) text: String,
    /// When the first key of this burst, and the last, came.
    first: web_time::Instant,
    last: web_time::Instant,
}

/// The chart follows typing once the last key was this long ago, at the
/// most ([`typing_pause`]).
pub const TYPING_SETTLE: std::time::Duration = std::time::Duration::from_millis(150);

/// How long typing pauses before the page follows it, when drawing the page
/// takes `drawing`: every key shows where that is quick, and where it isn't
/// a run of keys is typed without waiting on it.
pub(crate) fn typing_pause(drawing: std::time::Duration) -> std::time::Duration {
    (drawing * 3 / 2).clamp(std::time::Duration::from_millis(30), TYPING_SETTLE)
}

/// Whatever the typing, the chart follows when its first key is this old
/// (a long run of keys is never kept from the page for longer).
pub const TYPING_LONGEST: std::time::Duration = std::time::Duration::from_millis(1500);

/// Whether changes made from `first` to `last` have settled by `now`: left
/// alone for `pause`, or begun [`TYPING_LONGEST`] ago.
pub(crate) fn settled(first: web_time::Instant, last: web_time::Instant, pause: std::time::Duration, now: web_time::Instant) -> bool {
    now.duration_since(last) >= pause || now.duration_since(first) >= TYPING_LONGEST
}

/// The player is told the chart once it has been left alone this long, or as
/// Play is pressed; while it plays, [`TYPING_LONGEST`] after a change at the
/// latest. Laying it out as notes takes longer than drawing it, and a key
/// typed meanwhile would wait for it.
pub const HEARD_SETTLE: std::time::Duration = std::time::Duration::from_millis(600);

/// Typing this long after the last key is a new undo step.
pub const TYPING_PAUSE: std::time::Duration = std::time::Duration::from_millis(1000);

/// What the choice of who the chart is shown for is remembered as.
const SHOWN_FOR: &str = "shown-for";

/// What the page leaves out, as it's remembered.
const LEFT_OUT: &str = "left-out";

impl Keyflow {
    /// The window's state, made once in its root, over `library`, opening
    /// `open` (or the library's first chart) on the chart space.
    pub fn new(
        library: Vec<Entry>,
        open: Option<Entry>,
        saved: Option<EventHandler<OpenChart>>,
        player: Option<crate::playback::Player>,
        opener: Option<Opener>,
        supply: Option<Supply>,
    ) -> Keyflow {
        // A library that is only listed starts on Home: nothing in it is read yet.
        let shown_for = supply
            .as_ref()
            .and_then(|supply| supply.memory.as_ref()?.0.get(SHOWN_FOR))
            .and_then(|who| crate::shown::ShownFor::named(&who))
            .unwrap_or_default();
        let left_out = supply
            .as_ref()
            .and_then(|supply| supply.memory.as_ref()?.0.get(LEFT_OUT))
            .map(|kept| crate::shown::LeftOut::named(&kept))
            .unwrap_or_default();
        let lengths = supply
            .as_ref()
            .and_then(|supply| supply.memory.as_ref()?.0.get(crate::length_pad::LENGTHS))
            .map(|kept| crate::length_pad::Lengths::named(&kept))
            .unwrap_or_default();
        let home_first = supply.as_ref().is_some_and(|supply| supply.home_first);
        let first = open
            .or_else(|| library.first().cloned().filter(|_| !home_first))
            .filter(|entry| !entry.unread);
        let (live, without) = first
            .as_ref()
            .map_or((None, None), |entry| Opener::open(opener.as_ref(), entry, crate::live::Start::Kept));
        let chart = first
            .as_ref()
            .map_or_else(|| OpenChart::new("Untitled", ""), |entry| entry.opened_on(live.as_ref()));
        let last_page = chart.page().unwrap_or_default();
        let mut spaces = Spaces::of(parts::spaces());
        if first.is_some() {
            spaces.go(SpaceId::Chart.id());
        }
        let buffer = chord_chart_view::view::editor_state::EditorState::new(chart.text.clone());
        // The text's hints off until asked for (`text.hints`).
        chord_chart_view::lang::set_section_hints_enabled(false);
        chord_chart_view::lang::set_overlays_enabled(false);
        Keyflow {
            chart: Signal::new(chart),
            tabs: Signal::new(crate::tabs::Tabs::starting(first.is_some())),
            spaces: Signal::new(spaces),
            page: Signal::new(PageState::default()),
            help: Signal::new(false),
            going_to: Signal::new(false),
            naming: Signal::new(None),
            untouched: Signal::new(None),
            transposing: Signal::new(false),
            pasting: Signal::new(false),
            paste_draft: Signal::new(String::new()),
            menu: Signal::new(None),
            viewport: Signal::new(None),
            sheet: Signal::new(None),
            bare: Signal::new(true),
            touch: Signal::new(crate::touch_edit::Touch {
                lengths,
                ..crate::touch_edit::Touch::default()
            }),
            stage: Signal::new(None),
            hints: Signal::new(false),
            shown_for: Signal::new(shown_for),
            left_out: Signal::new(left_out),
            said: Signal::new(None),
            note: Signal::new(None),
            player: Signal::new(player),
            playhead: Signal::new(-1.0),
            follows: Signal::default(),
            resume: Signal::new(0.0),
            hear_notes: Signal::new(true),
            mix: Signal::new(1.0),
            piano_muted: Signal::new(false),
            marking: Signal::default(),
            pen: Signal::default(),
            last_pen: Signal::default(),
            practising: Signal::default(),
            practices: Signal::default(),
            has_reference: Signal::new(false),
            ends: Signal::new(f64::INFINITY),
            has_melody: Signal::new(false),
            section_bars: Signal::new(8),
            clipboard: Signal::new(None),
            selecting: Signal::new(None),
            tempo_mark: Signal::new(tempo_counted(&last_page)),
            agreed: Signal::new(buffer.doc.to_string()),
            text_picked: Signal::new(Vec::new()),
            editor: Signal::new(buffer),
            // Until the text is pressed: the page's keys work from the start.
            text_focused: Signal::new(false),
            charts_opened: Signal::new(0),
            text_pressed: Signal::new(0),
            keys_asked: Signal::new(0),
            text_hover: Signal::new(None),
            library: Signal::new(library),
            last_page: Signal::new(last_page),
            saved,
            supply: Signal::new(supply),
            opening: Signal::new(Opening::Idle),
            wanted: Signal::new(None),
            saving: Signal::new(Saving::Idle),
            imports: Signal::new(crate::import::Imports::default()),
            seen: Signal::new(live.as_ref().map_or(0, crate::live::Live::changed)),
            live: Signal::new(live),
            without: Signal::new(without),
            opener: Signal::new(opener),
            typing: Signal::new(None),
            typed: Signal::new(None),
            unheard: Signal::new(None),
            others: Signal::new(Vec::new()),
            pointer: Signal::new(None),
            pointed: Signal::new(None),
            keys: Signal::new(WindowKeys::default()),
            scope: dioxus::core::current_scope_id(),
        }
    }

    /// The keys handed to the engraved page: what the window runs its actions through.
    #[must_use]
    pub fn keys(&self) -> WindowKeys {
        self.keys.peek().clone()
    }

    /// The keyboard the page's, from the text or whatever else has it.
    pub fn page_takes_keys(self) {
        let (mut text, mut asked) = (self.text_focused, self.keys_asked);
        if *text.peek() {
            text.set(false);
        }
        *asked.write() += 1;
    }

    /// The space on show.
    #[must_use]
    pub fn space(&self) -> SpaceId {
        match self.spaces.read().current().id {
            id if id == SpaceId::Home.id() => SpaceId::Home,
            id if id == SpaceId::Setlists.id() => SpaceId::Setlists,
            _ => SpaceId::Chart,
        }
    }

    /// `action` done: the toolbar's, the palette's, a key's, an agent's.
    pub fn run(mut self, action: Action) {
        self.flush_typed();
        self.note.set(None);
        // The sheet a chart is pasted in gives way to what's done next.
        if *self.pasting.peek() {
            self.pasting.set(false);
        }
        // One sheet asks at a time: another left under it would have no keyboard.
        // And a panel asked for with one open is seen, not left behind it.
        let panel = matches!(action, Action::Palette | Action::TextPanel | Action::Inspector);
        if panel || matches!(action, Action::TransposeTo | Action::NewChart | Action::CopyChart) {
            if self.naming.peek().is_some() {
                self.naming.set(None);
            }
            if *self.transposing.peek() {
                self.transposing.set(false);
            }
        }
        // The chart's page with no chart open is a new one, never a blank
        // page that keeps nothing.
        let onto_the_page = matches!(action.does(), Does::Page(_)) || action == Action::Space(SpaceId::Chart);
        if onto_the_page && let Err(why) = self.some_chart() {
            self.said.set(Some(why));
            return;
        }
        let said = match action.does() {
            Does::Page(view) => {
                self.go(SpaceId::Chart);
                // Naming the section of a bar or beat selected: the section
                // selected first (the page names a selected section).
                if action == Action::RenameSection
                    && let Some(section) = self.selected_section()
                    && !matches!(self.page.peek().selected, notation_view::gesture::Selected::Section(_))
                {
                    let selected = notation_view::gesture::Selected::Section(section);
                    // A page not mounted yet has nothing to select: the
                    // rename below says so itself.
                    let _ = self.keys().select(selected);
                    self.page.write().selected = selected;
                }
                // What leads into a long rest goes before the whole of it,
                // wherever in it was clicked.
                if matches!(action, Action::KeyChange | Action::Words | Action::Cue)
                    && let Some((bar, _)) = self.selected_bars()
                    && let Some((first, _)) = chart_editing::long_rest_at(&self.chart.peek().text, bar)
                    && first != bar
                {
                    let selected = notation_view::gesture::Selected::Bar(first);
                    let _ = self.keys().select(selected);
                    self.page.write().selected = selected;
                }
                self.keys.peek().run(view).err()
            }
            Does::Slots(slots) => self.show_panel(action, slots),
            Does::Own => match action {
                Action::Space(SpaceId::Setlists) if self.setlists().is_none() => Some("No setlists here".to_owned()),
                Action::Space(space) => {
                    self.go(space);
                    let open = *self.sheet.peek();
                    self.sheet.set(crate::arrangement::sheet_after(open, action));
                    None
                }
                Action::CloseSheet => {
                    self.sheet.set(None);
                    None
                }
                Action::ChartOnly if self.phone() => {
                    self.go(SpaceId::Chart);
                    let only = self.chart_only();
                    self.sheet.set(None);
                    self.bare.set(!only);
                    None
                }
                Action::ChartOnly => Some("Only a phone's window hides its bars".to_owned()),
                Action::PreviousSection | Action::NextSection => {
                    let starts = crate::navigation::section_starts(&self.last_page.peek());
                    if let Some(to) = crate::navigation::section_step(&starts, self.at(), action == Action::NextSection) {
                        self.seek(to);
                    }
                    None
                }
                Action::Degree(degree) => self.write_degree(degree).err(),
                Action::Mark(mark) => self.mark(mark).err(),
                Action::Articulate(articulation) => self.articulate(articulation).err(),
                Action::AddSection(kind) => self.add_section(kind).err(),
                Action::Clef(clef) => self.section_clef(crate::actions::clef_word(clef)).err(),
                Action::CutNotes if self.whole_bars().is_some() => self.cut_bars().err(),
                Action::CutNotes if !self.on_notes() && !self.on_symbol() => Some("Select the bars, notes or chord to cut".to_owned()),
                Action::CopyBars | Action::CutNotes if self.on_notes() || self.on_symbol() => {
                    // What is pasted next is these, not bars copied before.
                    let mut clipboard = self.clipboard;
                    clipboard.set(None);
                    let cut = action == Action::CutNotes;
                    self.keys()
                        .run(if cut {
                            chart::ChartViewAction::ChartCut
                        } else {
                            chart::ChartViewAction::ChartCopy
                        })
                        .err()
                }
                Action::PasteBars if self.clipboard.peek().is_none() => self.keys().run(chart::ChartViewAction::ChartPaste).err(),
                Action::Transpose(by) if self.on_notes() => self.keys().run(chart::ChartViewAction::StepPitch { up: by > 0 }).err(),
                Action::CutNotes => None,
                Action::CopyBars | Action::CopyChords => match self.copy_bars(action == Action::CopyChords) {
                    Ok(kept) => {
                        self.note.set(Some(kept));
                        None
                    }
                    Err(why) => Some(why),
                },
                Action::PasteBars => self.paste_bars().err(),
                Action::PasteAsNewBars => self.paste_as_new_bars().err(),
                Action::Repeat => self.repeat().err(),
                Action::LongRest => self.long_rest().err(),
                Action::Pickup(numerator, denominator) => self.pickup(numerator, denominator).err(),
                Action::Transpose(by) => self.transpose(by).err(),
                Action::TransposeTo => {
                    self.transposing.set(true);
                    None
                }
                Action::SaveSnippet => match self.save_snippet() {
                    Ok(kept) => {
                        self.note.set(Some(kept));
                        None
                    }
                    Err(why) => Some(why),
                },
                Action::InsertSnippet(n) => self.insert_snippet(n).err(),
                Action::SectionAgain | Action::RemoveSection | Action::SectionEarlier | Action::SectionLater | Action::UnlinkSection => {
                    self.change_structure(action)
                }
                Action::Help => {
                    self.help.toggle();
                    None
                }
                Action::GoTo => {
                    self.going_to.toggle();
                    None
                }
                Action::Hints => {
                    let on = !*self.hints.peek();
                    chord_chart_view::lang::set_section_hints_enabled(on);
                    chord_chart_view::lang::set_overlays_enabled(on);
                    let mut hints = self.hints;
                    hints.set(on);
                    // The editor redrawn: its decorations read the switches.
                    let mut editor = self.editor;
                    editor.write();
                    None
                }
                Action::HearNotes => {
                    let on = !*self.hear_notes.peek();
                    self.hear_notes.set(on);
                    let told = if on {
                        "Notes are heard as you enter them"
                    } else {
                        "Notes are silent as you enter them"
                    };
                    self.note.set(Some(told.to_owned()));
                    None
                }
                Action::Mix(step) => {
                    // Read, and let go, before it's set.
                    let now = *self.mix.peek();
                    self.set_mix(now + 0.1 * f32::from(step));
                    None
                }
                Action::Speed(step) => {
                    self.practise(|now| now.stepped(step));
                    None
                }
                Action::Click => {
                    self.practise(|now| Practice { click: !now.click, ..now });
                    None
                }
                Action::Plays => {
                    self.practise(|now| Practice {
                        plays: now.plays.next(),
                        ..now
                    });
                    None
                }
                Action::Loop => self.toggle_loop(),
                Action::Annotate => {
                    self.go(SpaceId::Chart);
                    self.sheet.set(None);
                    self.toggle_pen();
                    None
                }
                Action::Play => self.play(),
                Action::Stop => self.stop(),
                Action::NewChart => self.new_chart().err(),
                Action::Input(_) => {
                    self.go(SpaceId::Chart);
                    self.toggle_lengths();
                    None
                }
                Action::ChartSetup => {
                    self.set_up_at(notation_view::engraving::Opening::Title);
                    None
                }
                // Kept once it has a name ([`Keyflow::copy_chart`]).
                Action::CopyChart => match self.copy_blocked() {
                    None => {
                        self.naming.set(Some(crate::naming::Naming::Copy));
                        None
                    }
                    why => why,
                },
                Action::Print | Action::PrintParts | Action::SaveFile | Action::SaveAs(_) => self.hand_out(action),
                Action::ShowFor(who) => {
                    self.show_for(who);
                    None
                }
                Action::ShowLyrics | Action::ShowCues => {
                    let mut left = *self.left_out.peek();
                    let which = if action == Action::ShowLyrics {
                        &mut left.words
                    } else {
                        &mut left.cues
                    };
                    *which = !*which;
                    self.leave_out(left);
                    None
                }
                Action::CloseTab => self.close_shown(),
                Action::NextTab => {
                    self.step_tab(1);
                    None
                }
                Action::PreviousTab => {
                    self.step_tab(-1);
                    None
                }
                Action::NextSong => self.step_song(1),
                Action::PreviousSong => self.step_song(-1),
                // With the pen out they're the marks' steps.
                Action::Undo | Action::Redo if self.pen.peek().is_some() => {
                    self.step_marks(action == Action::Undo);
                    None
                }
                Action::Undo | Action::Redo => {
                    // The chord just written may be what's undone.
                    let mut touch = self.touch;
                    if touch.peek().wrote.is_some() {
                        touch.write().wrote = None;
                    }
                    self.history(if action == Action::Undo {
                        project::HistoryAction::Undo
                    } else {
                        project::HistoryAction::Redo
                    })
                }
                _ => None,
            },
        };
        self.said.set(said);
    }

    /// The selected section's page number (from 1): a section label
    /// selected, else the section of the selected bar or beat.
    fn selected_section(self) -> Option<u32> {
        use notation_view::gesture::Selected;
        let page = self.last_page.peek().clone();
        match self.page.peek().selected {
            Selected::Section(n) => Some(n),
            Selected::Bar(bar) | Selected::Beat { bar, .. } | Selected::Bars { from: bar, .. } => page
                .sections
                .iter()
                .position(|s| s.bars.iter().any(|b| b.number == bar))
                .map(|at| u32::try_from(at + 1).unwrap_or(u32::MAX)),
            Selected::Nothing => None,
        }
    }

    /// A section action done to the song (its structure, its audio moved
    /// whole); what it couldn't do, or what needs a look, said back.
    fn change_structure(self, action: Action) -> Option<String> {
        use session_chart::structure::SongEdit;
        let Some(section) = self.selected_section() else {
            return Some("Select a section, or a bar in it".to_owned());
        };
        let (region, before, after) = {
            let chart = self.chart.peek();
            let region = |n: u32| chart.region_of(n);
            (region(section), region(section.saturating_sub(1)), region(section + 2))
        };
        let Some(region) = region else {
            return self.change_sections(action, section).err();
        };
        let edit = match action {
            Action::SectionAgain => SongEdit::Duplicate { region },
            Action::RemoveSection => SongEdit::Remove { region },
            Action::SectionEarlier => match before {
                Some(before) => SongEdit::Move {
                    region,
                    before: Some(before),
                },
                None => return Some("It's the first section already".to_owned()),
            },
            Action::SectionLater => SongEdit::Move { region, before: after },
            _ => SongEdit::Unlink { region },
        };
        let mut said = None;
        let before_revision = self.chart.peek().revision;
        let mut note = None;
        self.change(|chart| {
            said = match chart.structure(&edit) {
                Ok(looks) if looks.is_empty() => None,
                Ok(looks) => {
                    note = Some(format!("Needs a look: {}", looks.join("; ")));
                    None
                }
                Err(why) => Some(why),
            };
        });
        let mut told = self.note;
        told.set(note);
        let _ = before_revision; // the change saves itself when it changed the chart
        said
    }

    /// A section action done to a chart that is no song's: to its text.
    fn change_sections(self, action: Action, section: u32) -> Result<(), String> {
        use chart::ChartAction;
        use notation_view::gesture::Selected;
        let sections = u32::try_from(self.last_page.peek().sections.len()).unwrap_or(u32::MAX);
        let (edit, then) = match action {
            Action::SectionAgain => {
                let text = chart_editing::section_again(&self.chart.peek().text, section).map_err(|why| why.to_string())?;
                (ChartAction::SetChartText { text }, section + 1)
            }
            Action::RemoveSection => {
                let (from, to) = self.section_bars(section).ok_or("Select a section with bars")?;
                (ChartAction::RemoveBars { from, to }, section.min(sections.saturating_sub(1)))
            }
            Action::SectionEarlier if section <= 1 => return Err("It's the first section already".to_owned()),
            Action::SectionEarlier => (ChartAction::MoveSection { section, to: section - 1 }, section - 1),
            Action::SectionLater if section >= sections => return Err("It's the last section already".to_owned()),
            Action::SectionLater => (ChartAction::MoveSection { section, to: section + 1 }, section + 1),
            _ => return Err("Only a song's sections are linked".to_owned()),
        };
        let mut refused = None;
        self.change(|chart| refused = chart.apply(&edit).err());
        if let Some(why) = refused {
            return Err(why.to_string());
        }
        self.select(Selected::Section(then));
        Ok(())
    }

    /// The key's chord on `degree` written on the selected beat (the
    /// palette's chords in the key).
    fn write_degree(self, degree: u8) -> Result<(), String> {
        // As it last read: anything typed since was made the chart's before
        // this ran, and a text that doesn't read refuses the chord itself.
        let page = self.last_page.peek().clone();
        let key = page
            .key
            .as_deref()
            .and_then(crate::theory::Key::read)
            .ok_or("the chart has no key")?;
        // Written as the chart writes its chords: by letter, or by degree.
        let chords = if page.in_numbers() { key.numbered() } else { key.chords() };
        let (chord, _) = chords.get(usize::from(degree.max(1) - 1)).cloned().ok_or("a degree is 1 to 7")?;
        let (bar, beat) = match self.page.peek().selected {
            notation_view::gesture::Selected::Beat { bar, beat } => (bar, beat),
            notation_view::gesture::Selected::Bar(bar) => (bar, 1),
            _ => return Err("Press a beat to put the chord there".to_owned()),
        };
        let mut refused = None;
        self.change(|chart| refused = chart.apply(&chart::ChartAction::SetChord { bar, beat, chord }).err());
        if let Some(why) = refused {
            return Err(why.to_string());
        }
        if let Some(struck) = notation_view::heard::Struck::chord_on(&self.last_page.peek(), bar, beat) {
            self.strike(&struck);
        }
        Ok(())
    }

    /// The selected beat's chord given `articulation`, or (it has it) its
    /// articulation taken off.
    fn articulate(self, articulation: chart::Articulation) -> Result<(), String> {
        use notation_view::gesture::Selected;
        // In note input: the input's selected chord; notes selected: them.
        if self.page.peek().input.mode.is_input() || self.on_notes() {
            return self.keys().run(chart::ChartViewAction::ToggleChordMark { articulation });
        }
        let (bar, beat) = match self.page.peek().selected {
            Selected::Beat { bar, beat } => (bar, beat),
            Selected::Bar(bar) => (bar, 1),
            _ => return Err("Press the beat of the chord to mark".to_owned()),
        };
        let on = !chart_editing::articulations_at(&self.chart.peek().text, bar, beat).contains(&articulation);
        let before = self.chart.peek().text.clone();
        let mut refused = None;
        self.change(|chart| {
            refused = chart
                .apply(&chart::ChartAction::SetArticulation {
                    bar,
                    beat,
                    articulation,
                    on,
                })
                .err()
        });
        match refused {
            Some(why) => Err(why.to_string()),
            None if self.chart.peek().text == before => {
                Err(format!("That mark doesn't go on bar {bar} from here: write it in the Text panel"))
            }
            None => Ok(()),
        }
    }

    /// A section of `kind` after the selected one (the last with none
    /// selected), of the palette's bar count, and selected: Enter names it.
    fn add_section(self, kind: crate::actions::SectionKind) -> Result<(), String> {
        self.add_section_of(kind, *self.section_bars.peek())
    }

    /// [`Self::add_section`], `bars` long.
    pub(crate) fn add_section_of(self, kind: crate::actions::SectionKind, bars: u32) -> Result<(), String> {
        let after = self
            .selected_section()
            .unwrap_or_else(|| u32::try_from(self.last_page.peek().sections.len()).unwrap_or(0));
        let mut refused = None;
        self.change(|chart| {
            refused = chart
                .apply(&chart::ChartAction::AddSection {
                    after,
                    name: kind.name().to_owned(),
                    bars,
                })
                .err()
        });
        if let Some(why) = refused {
            return Err(why.to_string());
        }
        // The new section selected, to name it or fill its bars (a second
        // add, or Enter, straight after must find it).
        self.select(notation_view::gesture::Selected::Section(after + 1));
        Ok(())
    }

    /// The selected section written in `clef`, the others as they were.
    fn section_clef(self, clef: &str) -> Result<(), String> {
        self.flush_typed();
        let section = self.selected_section().ok_or("Select a bar of the section first")?;
        let text = chart_editing::section_clef(&self.chart.peek().text, section, clef).map_err(|why| why.to_string())?;
        let mut refused = None;
        self.change(|chart| refused = chart.apply(&chart::ChartAction::SetChartText { text }).err());
        refused.map_or(Ok(()), |why| Err(why.to_string()))
    }

    /// The selected bars kept, or their `chords_only`, to paste: what's kept,
    /// said back.
    fn copy_bars(self, chords_only: bool) -> Result<String, String> {
        let (from, to) = self.bars_or_section().ok_or("Select the bars to copy")?;
        let text = self.chart.peek().text.clone();
        let copied = if chords_only {
            chart_editing::chords_in(&text, from, to).map(Clip::Chords)
        } else {
            chart_editing::snippet_of(&text, from, to, "Copied")
                .and_then(|snippet| chart_editing::bars_text(&snippet))
                .map(Clip::Bars)
        };
        let mut clipboard = self.clipboard;
        clipboard.set(Some(copied.map_err(|why| why.to_string())?));
        let what = if chords_only { "Copied the chords of" } else { "Copied" };
        Ok(if from == to {
            format!("{what} bar {from}")
        } else {
            format!("{what} bars {from}–{to}")
        })
    }

    /// The page without what `left` names from here on, in the next window too.
    pub fn leave_out(self, left: crate::shown::LeftOut) {
        let mut out = self.left_out;
        out.set(left);
        if let Some(memory) = self.supply.peek().as_ref().and_then(|supply| supply.memory.clone()) {
            memory.0.set(LEFT_OUT, &left.id());
        }
    }

    /// The chart shown for `who` from here on, in the next window too.
    pub fn show_for(self, who: crate::shown::ShownFor) {
        let mut shown = self.shown_for;
        shown.set(who);
        if let Some(memory) = self.supply.peek().as_ref().and_then(|supply| supply.memory.clone()) {
            memory.0.set(SHOWN_FOR, &who.id());
        }
    }

    /// The bars or the section selected `by` semitones up, their chords and
    /// notes; none selected, the whole chart, its keys too. A song's
    /// recording stays as it is.
    fn transpose(self, by: i8) -> Result<(), String> {
        self.apply_transposed(&chart::ChartAction::TransposeChart {
            semitones: by,
            bars: self.bars_to_transpose(),
        })
    }

    /// The whole chart, or `bars` of it, in the key on `key`.
    pub(crate) fn transpose_to(self, key: &str, way: chart::Way, bars: Option<chart::BarRange>) -> Result<(), String> {
        self.apply_transposed(&chart::ChartAction::TransposeChartTo {
            key: key.to_owned(),
            way,
            bars,
        })
    }

    fn apply_transposed(self, action: &chart::ChartAction) -> Result<(), String> {
        self.flush_typed();
        let mut refused = None;
        self.change(|chart| refused = chart.apply(action).err());
        refused.map_or(Ok(()), |why| Err(why.to_string()))
    }

    /// The bars, or the section's bars, selected to transpose alone.
    pub(crate) fn bars_to_transpose(self) -> Option<chart::BarRange> {
        self.whole_bars().map(|(from, to)| chart::BarRange { from, to })
    }

    /// The bars kept written over the bars from the selected one; chords
    /// kept, over their chords only.
    fn paste_bars(self) -> Result<(), String> {
        let copied = self.clipboard.peek().clone().ok_or("Copy some bars first (Ctrl+C)")?;
        let (bar, _) = self.bars_or_section().ok_or("Select the bar to paste at")?;
        let write = match copied {
            Clip::Bars(bars) => chart::ChartAction::WriteBars { bar, bars },
            Clip::Chords(chords) => chart::ChartAction::SetChartText {
                text: chart_editing::chords_over(&self.chart.peek().text, bar, &chords).map_err(|why| why.to_string())?,
            },
        };
        let mut refused = None;
        self.change(|chart| refused = chart.apply(&write).err());
        refused.map_or(Ok(()), |why| Err(why.to_string()))
    }

    /// The selected bars kept to paste, then taken out: one step.
    fn cut_bars(self) -> Result<(), String> {
        let (from, to) = self.whole_bars().ok_or("Select the bars to cut")?;
        let had = self.clipboard.peek().clone();
        self.copy_bars(false)?;
        let mut refused = None;
        self.change(|chart| refused = chart.apply(&chart::ChartAction::RemoveBars { from, to }).err());
        if let Some(why) = refused {
            // Nothing cut: nothing kept either.
            let mut clipboard = self.clipboard;
            clipboard.set(had);
            return Err(why.to_string());
        }
        let last = u32::try_from(self.last_page.peek().bars().count()).unwrap_or(from);
        self.select(notation_view::gesture::Selected::Bar(from.min(last)));
        let mut note = self.note;
        note.set(Some(if from == to {
            format!("Cut bar {from}")
        } else {
            format!("Cut bars {from}–{to}")
        }));
        Ok(())
    }

    /// The bars kept put in as new bars before the selection, which moves
    /// along; they are selected then.
    fn paste_as_new_bars(self) -> Result<(), String> {
        use notation_view::gesture::Selected;
        let Some(Clip::Bars(bars)) = self.clipboard.peek().clone() else {
            return Err("Copy some bars first (Ctrl+C)".to_owned());
        };
        let (before, _) = self.bars_or_section().ok_or("Select the bar to put them before")?;
        let last = before + chart_editing::bars_put(&bars) - 1;
        let mut refused = None;
        self.change(|chart| refused = chart.apply(&chart::ChartAction::InsertBars { before, bars }).err());
        if let Some(why) = refused {
            return Err(why.to_string());
        }
        self.select(if before == last {
            Selected::Bar(before)
        } else {
            Selected::Bars { from: before, to: last }
        });
        Ok(())
    }

    /// In note input the last note again; else the selected bars written over
    /// the ones after them, which are selected then: pressed again, again.
    fn repeat(self) -> Result<(), String> {
        use notation_view::gesture::Selected;
        if self.page.peek().input.mode.is_input() || self.on_notes() {
            return self.keys().run(chart::ChartViewAction::RepeatNote);
        }
        let (from, to) = self.selected_bars().ok_or("Select the bars to repeat")?;
        let text = self.chart.peek().text.clone();
        let snippet = chart_editing::snippet_of(&text, from, to, "Repeated").map_err(|why| why.to_string())?;
        let bars = chart_editing::bars_text(&snippet).map_err(|why| why.to_string())?;
        let mut refused = None;
        self.change(|chart| refused = chart.apply(&chart::ChartAction::WriteBars { bar: to + 1, bars }).err());
        if let Some(why) = refused {
            return Err(why.to_string());
        }
        let (first, last) = (to + 1, to + 1 + (to - from));
        self.select(if first == last {
            Selected::Bar(first)
        } else {
            Selected::Bars { from: first, to: last }
        });
        Ok(())
    }

    /// The selected bars one long rest (one a section, when they cross into
    /// another), whatever was written on them.
    fn long_rest(self) -> Result<(), String> {
        let (from, to) = self
            .selected_bars()
            .filter(|(from, to)| from != to)
            .ok_or("Select the bars to rest for: two or more")?;
        let mut done = Ok(());
        self.change(|chart| {
            done = chart_editing::rests_over(&chart.text, from, to).and_then(|rests| chart.apply_all(&rests));
        });
        done.map_err(|why| why.to_string())
    }

    /// The chart opened with a pickup that long, or with none (0).
    fn pickup(self, numerator: u8, denominator: u8) -> Result<(), String> {
        let mut done = Ok(());
        self.change(|chart| done = chart.apply(&chart::ChartAction::SetPickup { numerator, denominator }));
        done.map_err(|why| why.to_string())
    }

    /// `mark` on the selected bar, or off it when it's there. A range of
    /// bars repeated: its start and its end.
    fn mark(self, mark: crate::actions::Mark) -> Result<(), String> {
        use chart::{BarMark, ChartAction};
        use notation_view::gesture::Selected;
        // Over the notes selected: from the beat the first starts in to the
        // one the last ends in.
        let over = self.page.peek().notes.filter(|_| self.on_notes()).map(|notes| notes.over);
        let (from, to, at) = match self.page.peek().selected {
            _ if let Some([(from, beat), (to, _)]) = over => (from, to, u32::from(beat)),
            Selected::Beat { bar, beat } => (bar, bar, beat),
            // A mark selected is on its bar: the beat is the mark's.
            Selected::Bar(bar) => (
                bar,
                bar,
                self.page.peek().marked.as_ref().map_or(1, notation_view::marked::Marked::beat),
            ),
            Selected::Bars { from, to } => (from.min(to), from.max(to), 1),
            Selected::Section(_) | Selected::Nothing => return Err("Select a bar to mark".to_owned()),
        };
        let mut written = mark.bar_mark(*self.tempo_mark.peek());
        // A long rest is marked as the one bar it's drawn as.
        let text = self.chart.peek().text.clone();
        let range = from != to;
        let from = chart_editing::long_rest_at(&text, from).map_or(from, |(first, _)| first);
        let to = chart_editing::long_rest_at(&text, to).map_or(to, |(_, last)| last);
        match &mut written {
            BarMark::Hairpin { bars, beat, until, .. } | BarMark::Gradual { bars, beat, until, .. } => {
                *bars = u8::try_from(to - from + 1).unwrap_or(u8::MAX);
                if let Some([(_, first), (_, last)]) = over {
                    (*beat, *until) = (first, last);
                } else {
                    *beat = u8::try_from(at).unwrap_or(u8::MAX);
                }
            }
            BarMark::Dynamic { beat, .. } | BarMark::ATempo { beat } => *beat = u8::try_from(at).unwrap_or(u8::MAX),
            _ => {}
        }
        let bar = if matches!(written, BarMark::RepeatEnd { .. }) { to } else { from };
        let on = !mark.on(&crate::palette::marks_on(&text, bar, at));
        let mut actions = vec![ChartAction::SetBarMark {
            bar,
            mark: written.clone(),
            on,
        }];
        if written == BarMark::RepeatBar {
            // Every bar selected.
            actions.extend((from + 1..=to).map(|bar| ChartAction::SetBarMark {
                bar,
                mark: BarMark::RepeatBar,
                on,
            }));
        }
        if on && range {
            match written {
                BarMark::RepeatStart => actions.push(ChartAction::SetBarMark {
                    bar: to,
                    mark: BarMark::RepeatEnd { times: 2 },
                    on,
                }),
                BarMark::RepeatEnd { .. } => actions.push(ChartAction::SetBarMark {
                    bar: from,
                    mark: BarMark::RepeatStart,
                    on,
                }),
                BarMark::RepeatBar
                | BarMark::RepeatBars { .. }
                | BarMark::Dynamic { .. }
                | BarMark::Tempo { .. }
                | BarMark::Meter { .. }
                | BarMark::Ending { .. }
                | BarMark::Navigation { .. }
                | BarMark::Feel { .. }
                | BarMark::Break { .. }
                | BarMark::Barline { .. }
                | BarMark::Hairpin { .. }
                | BarMark::Gradual { .. }
                | BarMark::ATempo { .. } => {}
            }
        }
        let mut refused = None;
        self.change(|chart| refused = chart.apply_all(&actions).err());
        refused.map_or(Ok(()), |why| Err(why.to_string()))
    }

    /// Play from the selected bar, else from where it last stopped; while
    /// playing, stop (the playhead stays). Why it can't be heard (no sound
    /// card, the piano still loading) is a note: it plays all the same.
    fn play(self) -> Option<String> {
        if *self.playhead.peek() >= 0.0 {
            return self.stop();
        }
        let from = self
            .selected_from()
            // The chart alone shows no selection: it plays from its progress bar's place.
            .filter(|_| !self.chart_only())
            .unwrap_or(*self.resume.peek());
        self.play_from(from)
    }

    /// Play from `from` seconds, or from its loop's start. As [`play`](Self::play).
    pub(crate) fn play_from(self, from: f64) -> Option<String> {
        let Some(player) = self.player.peek().clone() else {
            return Some("No sound here: Keyflow's piano plays in the desktop app".to_owned());
        };
        let from = self.practice_now().starting(&self.last_page.peek(), from);
        self.tell_player();
        // Where it ended, it's over: from the top again.
        let from = if from >= *self.ends.peek() { 0.0 } else { from };
        player.0.play(from);
        let (mut playhead, mut note) = (self.playhead, self.note);
        playhead.set(from);
        // Playing all the same (the page follows): news, not a refusal.
        note.set(player.0.silent());
        None
    }

    /// The page at the playhead of who plays the song it's joined to, while
    /// nothing plays here. Whether it is. Called at the screen's pace.
    pub(crate) fn follow_joined(self, heard: &mut crate::live::HeardAt) -> bool {
        use crate::live::Follows;
        let theirs = self.live.peek().as_ref().and_then(|live| live.playing(heard));
        let (mut follows, mut playhead, mut resume) = (self.follows, self.playhead, self.resume);
        let was = *follows.peek();
        let now = crate::live::follow(was, theirs.is_some(), *playhead.peek() >= 0.0);
        if now != was {
            follows.set(now);
            if was == Follows::Theirs {
                resume.set(*playhead.peek());
                playhead.set(-1.0);
            }
        }
        if let (Follows::Theirs, Some(at)) = (now, theirs) {
            playhead.set(at);
        }
        now == Follows::Theirs
    }

    /// The chart changed: the player is told it when it settles.
    pub(crate) fn heard_later(self) {
        let now = web_time::Instant::now();
        let mut unheard = self.unheard;
        let first = unheard.peek().map_or(now, |(first, _)| first);
        unheard.set(Some((first, now)));
    }

    /// The player told the chart, once it's been left alone for
    /// [`HEARD_SETTLE`]. Called at the screen's pace.
    pub fn settle_heard(self) {
        let playing = *self.playhead.peek() >= 0.0;
        // Stopped, only a pause counts: nobody hears that it's behind.
        let due = self
            .unheard
            .peek()
            .is_some_and(|(first, last)| settled(if playing { first } else { last }, last, HEARD_SETTLE, web_time::Instant::now()));
        if due {
            self.tell_player();
        }
    }

    /// The player told the chart as it is, if it changed since it was.
    fn tell_player(self) {
        let mut unheard = self.unheard;
        if unheard.peek().is_none() {
            return;
        }
        unheard.set(None);
        let Some(player) = self.player.peek().clone() else { return };
        match crate::playback::heard(&self.chart.peek()) {
            Ok(heard) => {
                let mut has_reference = self.has_reference;
                if *has_reference.peek() != heard.has_tracks() {
                    has_reference.set(heard.has_tracks());
                }
                let mut has_melody = self.has_melody;
                if *has_melody.peek() != heard.has_melody() {
                    has_melody.set(heard.has_melody());
                }
                let mut ends = self.ends;
                ends.set(heard.ends);
                let practice = self.practice_now();
                let at = self.playhead.peek().max(*self.resume.peek());
                let looped = practice
                    .looped
                    .and_then(|bars| crate::practise::span(&self.last_page.peek(), bars, at));
                player.0.follow(&heard.practised(practice, looped));
            }
            Err(why) => {
                tracing::debug!(%why, "keyflow: nothing to hear");
                // Playing, it plays on as it last read; stopped, Play never
                // plays another chart's song.
                if *self.playhead.peek() < 0.0 {
                    player.0.follow(&crate::playback::Heard::nothing());
                }
            }
        }
    }

    /// Stopped once `at` is past the last bar and its sound, to play from the
    /// start again; not in a loop, nor under a recording, which may go on.
    pub(crate) fn stop_at_the_end(self, at: f64) {
        if self.practice_now().looped.is_some() || *self.has_reference.peek() || !crate::playback::is_over(&self.last_page.peek(), at) {
            return;
        }
        self.stop();
        let mut resume = self.resume;
        resume.set(0.0);
    }

    /// Stop; the playhead stays where it stopped, to play on from there.
    pub(crate) fn stop(self) -> Option<String> {
        if *self.follows.peek() == crate::live::Follows::Theirs {
            let mut follows = self.follows;
            follows.set(crate::live::Follows::Apart);
        } else {
            self.player.peek().clone()?.0.stop();
        }
        let (mut playhead, mut resume) = (self.playhead, self.resume);
        let at = *playhead.peek();
        if at >= 0.0 {
            resume.set(at);
        }
        playhead.set(-1.0);
        None
    }

    /// The piano's level set (held to 0..=1) and heard from the next block;
    /// muted, it's heard again.
    pub fn set_mix(self, piano: f32) {
        let piano = (piano.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        let (mut mix, mut muted) = (self.mix, self.piano_muted);
        mix.set(piano);
        muted.set(false);
        self.tell_level();
    }

    /// The piano muted, or heard again at its level.
    pub fn mute_piano(self) {
        let mut muted = self.piano_muted;
        let now = *muted.peek();
        muted.set(!now);
        self.tell_level();
    }

    fn tell_level(self) {
        let level = if *self.piano_muted.peek() { 0.0 } else { *self.mix.peek() };
        if let Some(player) = self.player.peek().clone() {
            player.0.level(level);
        }
    }

    /// Where the chart is, seconds: the playhead, or where Play starts again.
    #[must_use]
    pub fn at(&self) -> f64 {
        let playhead = *self.playhead.read();
        if playhead >= 0.0 { playhead } else { *self.resume.read() }
    }

    /// A bar pressed on the page, `seconds` the time it plays: played from
    /// there while playing, else played from there next.
    pub fn seek(self, seconds: f64) {
        let mut resume = self.resume;
        resume.set(seconds);
        if *self.playhead.peek() >= 0.0
            && *self.follows.peek() != crate::live::Follows::Theirs
            && let Some(player) = self.player.peek().clone()
        {
            player.0.play(seconds);
        }
    }

    /// How the chart shown is practised, for a page to draw.
    #[must_use]
    pub fn practice(&self) -> Practice {
        self.practices.read().get(&self.chart.read().from).copied().unwrap_or_default()
    }

    /// [`Self::practice`], for an action or the clock: nothing drawn again.
    #[must_use]
    pub fn practice_now(&self) -> Practice {
        self.practices.peek().get(&self.chart.peek().from).copied().unwrap_or_default()
    }

    /// The chart shown practised another way, heard at once: playing, it
    /// plays on from the same place in the song.
    pub fn practise(self, change: impl FnOnce(Practice) -> Practice) {
        let (was, from) = (self.practice_now(), self.chart.peek().from.clone());
        let now = change(was);
        if now == was {
            return;
        }
        let mut practices = self.practices;
        practices.write().insert(from, now);
        self.heard_later();
        let at = *self.playhead.peek();
        let Some(player) = self.player.peek().clone().filter(|_| at >= 0.0) else {
            return;
        };
        self.tell_player();
        let to = now.starting(&self.last_page.peek(), at);
        if now.speed != was.speed || to != at {
            player.0.play(to);
        }
    }

    /// The selected bars, else the section playing, played round; looping
    /// already, on to the end.
    fn toggle_loop(self) -> Option<String> {
        if self.practice_now().looped.is_some() {
            self.practise(|now| Practice { looped: None, ..now });
            return None;
        }
        let at = self.playhead.peek().max(*self.resume.peek());
        let bars = self.selected_bars().filter(|(from, to)| from != to && !self.chart_only());
        let Some(bars) = bars.or_else(|| crate::practise::section_at(&self.last_page.peek(), at)) else {
            return Some("No bars to loop".to_owned());
        };
        self.practise(|now| Practice { looped: Some(bars), ..now });
        None
    }

    /// The library's snippets, in its order: what the palette offers,
    /// numbered from 1.
    #[must_use]
    pub fn snippets(&self) -> Vec<Entry> {
        self.library.read().iter().filter(|entry| entry.snippet).cloned().collect()
    }

    /// Whether notes themselves are selected, not a chord or bars.
    fn on_notes(self) -> bool {
        let page = self.page.peek();
        page.notes.is_some() && matches!(page.selected, notation_view::gesture::Selected::Beat { .. })
    }

    /// The bars selected as bars or as a section, or the one a beat with
    /// nothing on it is in; not a chord or note in one.
    fn whole_bars(self) -> Option<(u32, u32)> {
        use notation_view::gesture::Selected;
        match self.page.peek().selected {
            Selected::Bar(_) | Selected::Bars { .. } | Selected::Section(_) => self.bars_or_section(),
            Selected::Beat { .. } if !self.on_notes() && !self.on_symbol() => self.selected_bars(),
            Selected::Beat { .. } | Selected::Nothing => None,
        }
    }

    /// The selected bars, or the bars of the section selected.
    fn bars_or_section(self) -> Option<(u32, u32)> {
        match self.page.peek().selected {
            notation_view::gesture::Selected::Section(section) => self.section_bars(section),
            _ => self.selected_bars(),
        }
    }

    /// The bars of section `section` (from 1), first to last.
    fn section_bars(self, section: u32) -> Option<(u32, u32)> {
        let page = self.last_page.peek();
        let bars = &page.sections.get(section.checked_sub(1)? as usize)?.bars;
        Some((bars.first()?.number, bars.last()?.number))
    }

    /// Whether a beat with a chord symbol on it is selected, not its notes.
    fn on_symbol(self) -> bool {
        let page = self.page.peek();
        !page.input.mode.is_input() && page.notes.is_none() && notation_view::symbols::on_page(&self.last_page.peek(), page.selected)
    }

    /// Whether a tuplet has something to divide: note input, or notes selected.
    fn divides(self) -> bool {
        let page = self.page.peek();
        page.input.mode.is_input() || page.notes.is_some()
    }

    /// The selected bars, first to last.
    /// When the bars selected first play, seconds.
    pub(crate) fn selected_from(self) -> Option<f64> {
        let (bar, _) = self.selected_bars()?;
        let page = self.last_page.peek();
        page.bar(bar)?.plays.first().map(|(start, _)| *start)
    }

    fn selected_bars(self) -> Option<(u32, u32)> {
        use notation_view::gesture::Selected;
        match self.page.peek().selected {
            Selected::Beat { bar, .. } | Selected::Bar(bar) => Some((bar, bar)),
            Selected::Bars { from, to } => Some((from.min(to), from.max(to))),
            Selected::Section(_) | Selected::Nothing => None,
        }
    }

    /// The selected bars kept as a snippet, saved next to the chart and
    /// offered in the palette from now on. What it was called, said back.
    fn save_snippet(self) -> Result<String, String> {
        let (from, to) = self.bars_or_section().ok_or("Select the bars to keep as a snippet")?;
        let chart = self.chart.peek().clone();
        if chart.snippet {
            return Err("This is a snippet already".to_owned());
        }
        let folder = std::path::Path::new(&chart.from)
            .parent()
            .filter(|folder| !chart.from.is_empty() && !folder.as_os_str().is_empty())
            .map(std::path::Path::to_path_buf)
            .ok_or("Open a chart from a file: its snippets are kept next to it")?;
        let bars = if from == to {
            format!("bar {from}")
        } else {
            format!("bars {from}–{to}")
        };
        let name = format!("{} {bars}", chart.title);
        let text = chart_editing::snippet_of(&chart.text, from, to, &name).map_err(|why| why.to_string())?;
        let taken: Vec<String> = self.library.peek().iter().map(|entry| entry.from.clone()).collect();
        let path = (1..)
            .map(|n| folder.join(snippet_file(&name, n)))
            .find(|path| !taken.contains(&path.display().to_string()) && !path.exists())
            .expect("a name not taken yet");
        let entry = Entry {
            title: name.clone(),
            from: path.display().to_string(),
            text,
            song: None,
            snippet: true,
            unread: false,
        };
        if let Some(saved) = self.saved {
            saved.call(OpenChart {
                revision: 1,
                ..entry.opened()
            });
        }
        let mut library = self.library;
        library.write().push(entry);
        Ok(format!("Kept as a snippet: {name}"))
    }

    /// An empty chart opened at once, its first beat selected, to be named
    /// and set up whenever that's wanted ([`Keyflow::set_up_at`]). It has a
    /// place no other chart has, but is kept there, and listed, only once
    /// something is entered ([`Keyflow::entered`]): until then New chart
    /// shows this one again. Where it goes is the app's ([`Supply::place`]),
    /// else beside the library's charts.
    ///
    /// # Errors
    ///
    /// There is nowhere to keep it, in words.
    pub fn new_chart(self) -> Result<(), String> {
        // What was typed in the last one and isn't the chart's yet makes it one.
        self.flush_typed();
        let waiting = self.untouched.peek().clone().filter(|entry| self.is_open(&entry.from));
        let entry = match waiting {
            Some(entry) => entry,
            None => {
                let place = self.supply.peek().as_ref().and_then(|supply| supply.place.clone());
                match place {
                    Some(place) => (place.0)(&self.library.peek(), crate::naming::UNNAMED)?,
                    None => self.place_beside(crate::naming::UNNAMED, &|_| new_chart_text())?,
                }
            }
        };
        let mut untouched = self.untouched;
        untouched.set(Some(entry.clone()));
        self.open_as(&entry, crate::live::Start::New);
        let (mut bare, mut note) = (self.bare, self.note);
        bare.set(false);
        // Its first beat selected: a letter is its first chord, N its notes.
        self.select(notation_view::gesture::Selected::Beat { bar: 1, beat: 1 });
        // A phone goes straight into it, and would say so once its keys are away.
        note.set((!self.phone()).then(|| "New chart".to_owned()));
        // By thumb, its chords are written first.
        if self.phone() {
            self.edit_by_touch(crate::touch_edit::Pane::Chords);
        }
        Ok(())
    }

    /// A chart open, a new one when there was none.
    ///
    /// # Errors
    ///
    /// There is nowhere to keep one, in words.
    pub(crate) fn some_chart(self) -> Result<(), String> {
        if self.shown_tab().is_none() && self.opener.peek().is_some() {
            return self.new_chart();
        }
        Ok(())
    }

    /// The chart shown, new until now, has something entered in it: listed
    /// from here on, and its place its own.
    fn entered(self) {
        let from = self.chart.peek().from.clone();
        let mut untouched = self.untouched;
        let Some(mut entry) = untouched.peek().clone().filter(|entry| entry.from == from) else {
            return;
        };
        untouched.set(None);
        // A file made there since it was opened is someone's: never written
        // over. Nor is a chart another window has open there and hasn't
        // written yet. The document goes along to where the chart is kept.
        let on_disk = self.supply.peek().as_ref().is_none_or(|supply| supply.place.is_none());
        let live = self.live.peek().clone();
        let held = |at: &str| live.as_ref().is_none_or(|live| live.keep_at(at));
        if on_disk {
            let mut passed: Vec<String> = Vec::new();
            let mut at = from.clone();
            while std::path::Path::new(&at).exists() || !held(&at) {
                passed.push(at);
                match self.place_beside_but(crate::naming::UNNAMED, &|_| String::new(), &passed) {
                    Ok(free) => at = free.from,
                    Err(_) => {
                        at = from.clone();
                        break;
                    }
                }
            }
            if at != from {
                self.moved(&from, &at);
                entry.from = at;
            }
        } else {
            let _ = held(&from);
        }
        let chart = self.chart.peek().clone();
        entry.title = chart.title;
        // A library whose charts are read when they're opened lists this one so too: opened
        // again it is read as kept, not as it began.
        entry.unread = !on_disk && self.supply.peek().as_ref().is_some_and(|supply| supply.read.is_some());
        (entry.text, entry.song) = if entry.unread {
            (String::new(), None)
        } else {
            (chart.text, chart.song)
        };
        let mut library = self.library;
        // First, where it is after a reload too: it is what was made last.
        library.write().insert(0, entry);
    }

    /// The chart kept at `from` closed: one nothing was entered in is gone.
    pub(crate) fn left_untouched(self, from: &str) {
        let mut untouched = self.untouched;
        if untouched.peek().as_ref().is_some_and(|entry| entry.from == from) {
            untouched.set(None);
        }
    }

    /// Something of the chart shown that isn't its text (a mark of the pen)
    /// made: a new chart is kept for it.
    pub(crate) fn keep_if_new(self) {
        let new = self
            .untouched
            .peek()
            .as_ref()
            .is_some_and(|entry| entry.from == self.chart.peek().from);
        if new {
            self.save();
        }
    }

    /// Chart setup opened at `part` of the chart shown.
    pub fn set_up_at(self, part: notation_view::engraving::Opening) {
        let (mut spaces, mut sheet, mut naming) = (self, self.sheet, self.naming);
        spaces.go(SpaceId::Chart);
        sheet.set(None);
        naming.set(Some(crate::naming::Naming::Setup(part)));
    }

    /// The chart shown set up as `now` where it differs from `was`: one step.
    ///
    /// # Errors
    ///
    /// Why it can't be, in words: then nothing is changed.
    pub(crate) fn set_up(self, was: &crate::naming::Setup, now: &crate::naming::Setup) -> Result<(), String> {
        if was == now {
            return Ok(());
        }
        let mut refused = None;
        self.change(|chart| {
            let mut set = chart.clone();
            match now.write_on(was, &mut set) {
                Ok(()) => *chart = set,
                Err(why) => refused = Some(why),
            }
        });
        refused.map_or(Ok(()), Err)
    }

    /// A new chart's entry in the folder of the open chart or the library's
    /// first, named `base` (or `base 2`…) by a name no file there has (a disk's
    /// way); `text` is the chart it opens on, given the name.
    pub(crate) fn place_beside(self, base: &str, text: &dyn Fn(&str) -> String) -> Result<Entry, String> {
        self.place_beside_but(base, text, &[])
    }

    /// [`Keyflow::place_beside`], at none of the places `passed` over.
    fn place_beside_but(self, base: &str, text: &dyn Fn(&str) -> String, passed: &[String]) -> Result<Entry, String> {
        let folder = {
            let open = self.chart.peek().from.clone();
            let library = self.library.peek();
            std::iter::once(open)
                .chain(library.iter().map(|entry| entry.from.clone()))
                // Never inside a song's Session project.
                .filter(|from| !from.is_empty() && !from.ends_with(".session"))
                .find_map(|from| std::path::Path::new(&from).parent().map(std::path::Path::to_path_buf))
                .or_else(|| self.supply.peek().as_ref().and_then(|supply| supply.folder.clone()))
                .ok_or("Open a chart from a folder first: a new chart is kept beside it")?
        };
        let taken: Vec<String> = self.library.peek().iter().map(|entry| entry.from.clone()).collect();
        let (title, path) = (1..)
            .map(|n| {
                let title = if n == 1 { base.to_owned() } else { format!("{base} {n}") };
                let path = folder.join(format!("{}.kf", crate::naming::filed(&title).to_lowercase().replace(' ', "-")));
                (title, path)
            })
            .find(|(_, path)| {
                let at = path.display().to_string();
                !taken.contains(&at) && !passed.contains(&at) && !path.exists()
            })
            .expect("a name not taken yet");
        Ok(Entry {
            title: title.clone(),
            from: path.display().to_string(),
            text: text(&title),
            song: None,
            snippet: false,
            unread: false,
        })
    }

    /// Snippet `n` (from 1) written over the bars from the selected one.
    fn insert_snippet(self, n: u8) -> Result<(), String> {
        let snippet = self
            .snippets()
            .into_iter()
            .nth(usize::from(n.max(1) - 1))
            .ok_or_else(|| format!("There's no snippet {n}"))?;
        let (bar, _) = self.selected_bars().ok_or("Select the bar to drop the snippet at")?;
        let bars = chart_editing::bars_text(&snippet.text).map_err(|why| why.to_string())?;
        let mut refused = None;
        self.change(|chart| refused = chart.apply(&chart::ChartAction::WriteBars { bar, bars }).err());
        refused.map_or(Ok(()), |why| Err(why.to_string()))
    }

    /// A key pressed in the window, named as the window names it: Keyflow's
    /// own first, then the chart's (MuseScore's, the page's keymap). True
    /// when one ran.
    pub fn press(self, name: &str, ctrl: bool, alt: bool, shift: bool) -> bool {
        // A field open on the page (a chord, a name, words): the key is its.
        if self.space() == SpaceId::Chart && self.keys.peek().type_key(name, notation_view::keys::Held { shift, ctrl, alt }) {
            return true;
        }
        // Pasted into that field, what the system's clipboard holds: words
        // copied anywhere. The field takes no notice of the question.
        if self.space() == SpaceId::Chart
            && ctrl
            && !alt
            && !shift
            && name.eq_ignore_ascii_case("v")
            && self.keys.peek().type_key("Paste", notation_view::keys::Held::default())
        {
            let keys = self.keys;
            crate::clipboard::read(move |text| {
                // The field may have closed since: then it goes nowhere.
                let _ = keys.peek().type_key(
                    &format!("{}{text}", notation_view::keys::PASTED),
                    notation_view::keys::Held::default(),
                );
            });
            return true;
        }
        // Escape closes the sheet over the chart (a phone's panel) first.
        if name == "Escape" && self.sheet.peek().is_some() {
            self.run(Action::CloseSheet);
            return true;
        }
        // On Home there are no bars to paste to: a chart is. In a browser the
        // paste itself says what (`paste::Listens`), so its key is left alone.
        if self.space() == SpaceId::Home && Action::for_window_key(name, ctrl, alt, shift) == Some(Action::PasteBars) {
            if cfg!(target_arch = "wasm32") {
                return false;
            }
            self.open_paste();
            return true;
        }
        // Ctrl+2 is the duplet's, as Ctrl+3 is the triplet's, while there are
        // notes to divide.
        let duplet = |action: &Action| *action == Action::Space(SpaceId::Chart) && self.space() == SpaceId::Chart && self.divides();
        // Ctrl+D is a section's again, and on a beat, a bar or notes a
        // dynamic's. While the text is typed no field opens on the page.
        let dynamic = |action: &Action| {
            *action == Action::SectionAgain
                && self.space() == SpaceId::Chart
                && !*self.text_focused.peek()
                && self.page.peek().selected.bar().is_some()
        };
        let on_chart = self.space() == SpaceId::Chart;
        if let Some(action) = Action::for_window_key(name, ctrl, alt, shift)
            .filter(|action| !duplet(action) && !dynamic(action) && (on_chart || action.off_the_chart()))
        {
            self.run(action);
            return true;
        }
        if !on_chart {
            return false;
        }
        let held = notation_view::keys::Held { shift, ctrl, alt };
        match notation_view::keys::action_for(name, held) {
            Some(view) => {
                let said = self.keys.peek().run(view).err();
                let mut told = self.said;
                told.set(said);
                true
            }
            None => false,
        }
    }

    /// A browser's second key ([`Action::web_key`]) pressed: `code` is the
    /// key's place on the keyboard. True when one ran.
    pub fn web_key_down(self, code: &str, ctrl: bool, alt: bool, shift: bool) -> bool {
        match Action::for_web_key(code, ctrl, alt, shift) {
            Some(action) => {
                self.run(action);
                true
            }
            None => false,
        }
    }

    /// A key pressed on the keyboard ([`Keyflow::press`]), unless it's
    /// the Text panel's: while it has the keyboard, Enter, a space or a
    /// letter is text, never the page's or the transport's; only Ctrl and
    /// Alt keys are the window's, and of those none that moves the caret.
    pub fn key_down(self, name: &str, ctrl: bool, alt: bool, shift: bool) -> bool {
        if *self.text_focused.peek() && !ctrl && !alt {
            return false;
        }
        // What moves the caret or deletes is the text's whatever is held:
        // Ctrl+End, Ctrl+Backspace (a word, never a bar of the page), and
        // ⌘⇧↑, which selects to the top there and isn't a transpose. ⌘⇧V
        // pastes plain there.
        if *self.text_focused.peek()
            && (is_carets(name)
                || matches!(
                    Action::for_window_key(name, ctrl, alt, shift),
                    Some(Action::TransposeTo | Action::PasteAsNewBars)
                ))
        {
            return false;
        }
        self.press(name, ctrl, alt, shift)
    }

    pub(crate) fn go(&mut self, space: SpaceId) {
        if self.space() != space {
            self.spaces.write().go(space.id());
        }
    }

    /// The page read again from the chart's text; kept as it was when the
    /// text doesn't read.
    fn read_page(mut self) {
        // Read, and let go, before the title is written.
        let read = self.chart.peek().page();
        if let Ok(page) = read
            && *self.last_page.peek() != page
        {
            self.retitle(&page.title);
            self.marks_follow(&self.last_page.peek().clone(), &page);
            let tempo = tempo_counted(&page);
            if tempo_counted(&self.last_page.peek()) != tempo {
                self.tempo_mark.set(tempo);
            }
            self.last_page.set(page);
            self.keep_beat_in_bar();
        }
    }

    /// The beat selected, when its bar has just become shorter than that:
    /// the bar's last beat instead, so that what comes next has a beat to go on.
    fn keep_beat_in_bar(self) {
        let notation_view::gesture::Selected::Beat { bar, beat } = self.page.peek().selected else {
            return;
        };
        let Some(beats) = self
            .last_page
            .peek()
            .bar(bar)
            .map(chart::PageBar::beats)
            .filter(|beats| beat > *beats)
        else {
            return;
        };
        self.select(notation_view::gesture::Selected::Beat { bar, beat: beats });
    }

    /// `selected` selected on the page, and here at once: the page says so a
    /// frame later, and what's pressed straight after must find it.
    pub(crate) fn select(self, selected: notation_view::gesture::Selected) {
        // A page not mounted yet takes it from here when it is.
        let _ = self.keys().select(selected);
        let mut page = self.page;
        page.write().selected = selected;
        let (mut selecting, mut picked) = (self.selecting, self.text_picked);
        selecting.set(Some(selected));
        picked.set(Vec::new());
    }

    /// The chart called what its text calls it (a new chart, its title
    /// typed): the status line and Home's row say so.
    fn retitle(mut self, title: &str) {
        let title = title.trim();
        if title.is_empty() || self.chart.peek().title == title {
            return;
        }
        let from = self.chart.peek().from.clone();
        self.chart.write().title = title.to_owned();
        let mut library = self.library;
        if let Some(entry) = library.write().iter_mut().find(|entry| !from.is_empty() && entry.from == from) {
            entry.title = title.to_owned();
        }
    }

    /// `entry`, listed but not read, read by the app's reader and then opened.
    /// Why it couldn't be is said on Home, with the chart that was open still open.
    pub(crate) fn read_to_open(self, entry: Entry) {
        let mut opening = self.opening;
        let title = entry.title.clone();
        let mut wanted = self.wanted;
        if matches!(*opening.peek(), Opening::Reading { .. }) {
            return;
        }
        let reader = self.supply.peek().as_ref().and_then(|supply| {
            let sets = || supply.sets.as_ref().and_then(|sets| sets.read.clone());
            supply.read.clone().or_else(sets)
        });
        let Some(reader) = reader else {
            opening.set(Opening::Failed {
                title,
                why: "nothing here can read it".to_owned(),
            });
            return;
        };
        opening.set(Opening::Reading { title: title.clone() });
        let reading = (reader.0)(&entry);
        // In the window's own scope: leaving Home doesn't stop it.
        dioxus::core::spawn_forever(async move {
            let read = reading.await;
            if let Some(next) = wanted.take().filter(|next| next.from != entry.from) {
                opening.set(Opening::Idle);
                self.only_coming(&next.from);
                self.open(&next);
                return;
            }
            match read {
                // Not kept in the library: it stays listed, and opening it again reads what is kept now.
                Ok(read) => {
                    opening.set(Opening::Idle);
                    self.open(&read);
                }
                Err(why) => {
                    self.not_coming();
                    opening.set(Opening::Failed { title, why });
                }
            }
        });
    }

    /// The chart's tempo or meter as the control bar's display asks. A
    /// chart alone: its header line rewritten. A song's: its tempo map's
    /// own actions at its start, as one undo step, the sections kept on their
    /// bars; refused, with the reason, when it would move what the chart
    /// didn't make (recorded media, a map that changes later).
    pub fn set_header(self, tempo: Option<f64>, meter: Option<(u16, u16)>) {
        let mut refused = None;
        self.change(|chart| refused = chart.set_tempo(tempo, meter).err());
        let mut told = self.said;
        told.set(refused);
    }

    /// Section `section` (from 1) made `bars` bars long: bars added at its
    /// end or taken from it, as one step.
    pub fn resize_section(self, section: u32, bars: u32) {
        let numbers: Vec<u32> = self
            .last_page
            .peek()
            .sections
            .get(section.saturating_sub(1) as usize)
            // A pickup isn't one of its bars.
            .map(|s| s.bars.iter().filter(|b| !b.pickup).map(|b| b.number).collect())
            .unwrap_or_default();
        let (Some(&first), Some(&last)) = (numbers.first(), numbers.last()) else {
            return;
        };
        let have = numbers.len() as u32;
        let bars = bars.clamp(1, 64);
        let actions: Vec<chart::ChartAction> = if bars > have {
            (0..bars - have).map(|n| chart::ChartAction::AddBar { after: last + n }).collect()
        } else {
            (bars..have)
                .rev()
                .map(|n| chart::ChartAction::RemoveBar { bar: first + n })
                .collect()
        };
        let mut refused = None;
        self.change(|chart| refused = chart.apply_all(&actions).err());
        let mut told = self.said;
        told.set(refused.map(|why| why.to_string()));
    }

    /// A header line written (the Inspector's title, credit, count-in).
    pub fn set_header_line(self, field: chart::HeaderField, value: String) {
        let mut refused = None;
        self.change(|chart| refused = chart.apply(&chart::ChartAction::SetHeader { field, value }).err());
        let mut told = self.said;
        told.set(refused.map(|why| why.to_string()));
    }

    /// The chart's key from its first bar, as typed in the display (`F#m`).
    pub fn set_key(self, key: String) {
        let mut refused = None;
        self.change(|chart| refused = chart.apply(&chart::ChartAction::SetKey { bar: 1, key }).err());
        let mut told = self.said;
        told.set(refused.map(|why| why.to_string()));
    }

    pub fn change(self, change: impl FnOnce(&mut OpenChart)) {
        self.change_as(false, change);
    }

    /// The Text panel's buffer holds `text`. What was typed is the chart's
    /// when the typing pauses ([`Keyflow::settle_typed`]), or at once when
    /// anything else needs the chart as it is ([`Keyflow::flush_typed`]);
    /// the key itself costs the editor's work and no more.
    pub fn type_in(mut self, text: String) {
        if text == *self.agreed.peek() {
            // The chart's own text come back, or what was typed taken out again.
            if self.typed.peek().is_some() {
                self.typed.set(None);
            }
            return;
        }
        // Said again with nothing typed since (the caret moved, someone's
        // marks drawn again): the pause goes on.
        if self.typed.peek().as_ref().is_some_and(|typed| typed.text == text) {
            return;
        }
        let now = web_time::Instant::now();
        let first = self.typed.peek().as_ref().map_or(now, |typed| typed.first);
        self.typed.set(Some(Typed { text, first, last: now }));
    }

    /// The chart's text put in the buffer where the chart was changed
    /// elsewhere (an edit on the page, the palette, someone else's), what's
    /// typed and not the chart's yet kept over it. Gives where the caret
    /// went, if the buffer changed.
    pub(crate) fn text_follows(mut self) -> Option<usize> {
        use chord_chart_view::view::editor_state::{Changes, Selection, TransactionSpec};
        let text = self.chart.peek().text.clone();
        // The chart only caught up with the typing: the buffer has all of it already.
        if text == *self.agreed.peek() {
            return None;
        }
        let had = self.editor.peek().doc.to_string();
        let merged = crate::live::rebase(&self.agreed.peek(), &had, &text);
        self.agreed.set(text);
        // Only what changed: the caret and the rest stay.
        let (at, end, put) = crate::live::splice(&had, &merged);
        if at == end && put.is_empty() {
            return None;
        }
        let caret = self.editor.peek().selection.primary().head;
        let caret = crate::live::carried(caret, &had, &merged);
        let spec = TransactionSpec::new()
            .changes(Changes::replace(at..end, put))
            .selection(Selection::caret(caret))
            .user_event("remote");
        let next = self.editor.peek().update(spec);
        self.editor.set(next);
        Some(caret)
    }

    /// The page went from `before` to `now`: what the status line kept from
    /// earlier gives way to what the page says of it. A refusal stays while
    /// the selection it was about does, and what the player says while it plays.
    pub(crate) fn page_moved(self, before: &PageState, now: &PageState) {
        let (mut note, mut said) = (self.note, self.said);
        if speaks(before, now) && *self.playhead.peek() < 0.0 && note.peek().is_some() {
            note.set(None);
        }
        if before.selected != now.selected && said.peek().is_some() {
            said.set(None);
        }
    }

    /// Whether the page saying `selected` is it answering the text's caret.
    /// Not: it was chosen on the page, and what the text asked for before is past.
    pub(crate) fn echoed(self, selected: notation_view::gesture::Selected) -> bool {
        let mut picked = self.text_picked;
        let at = picked.peek().iter().position(|asked| *asked == selected);
        match at {
            Some(0) => {}
            Some(at) => drop(picked.write().drain(..at)),
            None if picked.peek().is_empty() => {}
            None => picked.write().clear(),
        }
        at.is_some()
    }

    /// `selected` (what the text's caret is in) selected on the chart.
    pub(crate) fn pick_from_text(self, selected: notation_view::gesture::Selected) {
        // More than a page would ever be behind by: a page not there (Home) says nothing back.
        const BEHIND: usize = 32;
        let mut picked = self.text_picked;
        let shown = picked.peek().last().copied().unwrap_or_else(|| self.page.peek().selected);
        if selected == notation_view::gesture::Selected::Nothing || selected == shown {
            return;
        }
        // No chart shown (Home): nothing to select on.
        if self.keys().select(selected).is_ok() {
            let mut picked = picked.write();
            if picked.len() >= BEHIND {
                picked.remove(0);
            }
            picked.push(selected);
        }
    }

    /// Whether there are changes that aren't kept anywhere yet: ones not
    /// written, typed and not the chart's yet, or typed in a song's chart and
    /// not read. What leaving should warn about.
    #[must_use]
    pub fn unsaved(&self) -> bool {
        self.typed.read().is_some() || self.chart.read().untaken.is_some() || self.saving.read().unsaved()
    }

    /// What was typed made the chart's now: its page, its document, its save.
    pub fn flush_typed(mut self) {
        if self.typed.peek().is_some() {
            self.typed.set(None);
        }
        // Read from the buffer itself: a key may be in it that nothing has been told of yet.
        let mine = self.editor.peek().doc.to_string();
        let base = self.agreed.peek().clone();
        if mine == base {
            return;
        }
        // Someone else's edit that has come meanwhile is in the chart first: what's typed is
        // made on it, never on the chart as it was before (a song is written whole).
        self.take_arrived();
        let text = crate::live::rebase(&base, &mine, &self.chart.peek().text);
        self.agreed.set(mine);
        self.change_as(true, |chart| chart.type_text(text));
    }

    /// What was typed made the chart's when the typing has paused, or has
    /// gone on for [`TYPING_LONGEST`]. Called at the screen's pace.
    pub fn settle_typed(self) {
        let due = self.typed.peek().as_ref().is_some_and(|typed| {
            settled(
                typed.first,
                typed.last,
                typing_pause(notation_view::engraving::last_took()),
                web_time::Instant::now(),
            )
        });
        if due {
            self.flush_typed();
        }
    }

    /// The chart changed by `change`, the change done to the shared
    /// document as its actions (one undo step, or part of the typing's),
    /// and told to `saved`.
    pub(crate) fn change_as(mut self, typed: bool, change: impl FnOnce(&mut OpenChart)) {
        // What was typed first: an edit made on a chart a moment old would
        // undo it. Then what arrived from someone else: likewise.
        if !typed {
            self.flush_typed();
            self.follow_arrived();
        }
        let (before, had, unread) = {
            let chart = self.chart.peek();
            (chart.revision, chart.text.clone(), chart.untaken.is_some())
        };
        change(&mut self.chart.write());
        let live = self.live.peek().clone();
        if let Some(live) = live {
            let actions = {
                let mut chart = self.chart.write();
                let mut actions = chart.take_actions();
                if chart.song.is_none() && chart.text != had {
                    use song_chart::SongChartAction;
                    // Typed over the text as it was: someone else's edit
                    // that arrived meanwhile is kept, ours made on it.
                    let now = live.project.latest().project.chart.text.unwrap_or_default();
                    if typed && now != had {
                        chart.text = crate::live::rebase(&had, &chart.text, &now);
                    }
                    let chart_action = if chart.text.trim().is_empty() {
                        SongChartAction::ClearChart
                    } else {
                        SongChartAction::SetChart { text: chart.text.clone() }
                    };
                    actions = vec![project::ProjectAction::SongChart(chart_action)];
                }
                actions
            };
            if !actions.is_empty() {
                if typed {
                    self.start_typing(&live);
                } else {
                    self.stop_typing();
                }
                if let Some(why) = (live.barred)() {
                    self.follow(&live);
                    self.said.set(Some(why));
                    self.read_page();
                    return;
                }
                let refused = live.project.execute_all(actions).err();
                // What the document made of it is the chart now (a refusal: as it was).
                self.follow(&live);
                if let Some(why) = refused {
                    self.said.set(Some(why.to_string()));
                }
            }
        }
        self.read_page();
        if self.chart.peek().revision != before {
            if !typed {
                self.touch_placed();
            }
            self.save();
            self.remember_unread(&self.chart.peek(), unread);
        }
    }

    /// The chart told to `saved`, when this copy writes its file or looks after what's entered in it.
    fn save(self) {
        self.entered();
        let writes = self.live.peek().as_ref().is_none_or(|live| live.keeper.is_told());
        if writes && let Some(saved) = self.saved {
            saved.call(self.chart.peek().clone());
        }
    }

    /// The chart read again from the document, as it is now.
    fn follow(mut self, live: &crate::live::Live) {
        let state = live.project.latest().project;
        self.chart.write().follow(&state);
        self.seen.set(live.changed());
    }

    /// The document changed from elsewhere (someone else's edit, or the
    /// song arriving): the chart read again. True when it changed.
    pub fn follow_arrived(self) -> bool {
        if self.live.peek().as_ref().is_none_or(|live| live.changed() == *self.seen.peek()) {
            return false;
        }
        let before = self.chart.peek().revision;
        // What's typed meets what arrived: made the chart's over it.
        self.flush_typed();
        self.take_arrived();
        self.chart.peek().revision != before
    }

    /// What arrived read into the chart, what's typed and isn't the chart's yet left waiting.
    fn take_arrived(self) {
        let Some(live) = self.live.peek().clone() else { return };
        if live.changed() == *self.seen.peek() {
            return;
        }
        let (before, unread) = {
            let chart = self.chart.peek();
            (chart.revision, chart.untaken.is_some())
        };
        let had = self.chart.peek().text.clone();
        self.follow(&live);
        self.remember_unread(&self.chart.peek(), unread);
        let changed = self.chart.peek().revision != before;
        if changed {
            // What the page holds by a bar's number is at that bar still.
            if let Some(moved) = crate::link::Moved::between(&had, &self.chart.peek().text) {
                self.keys().renumber(&notation_view::Renumbered {
                    bar: &|bar| moved.bar(bar),
                    section: &|section| moved.section(section),
                });
            }
            self.read_page();
        }
        // The one who kept the file closed: what it hadn't written is ours to.
        // What others changed is kept by whoever writes the file.
        if live.keeper.owed() || (changed && live.keeper.is_here()) {
            self.save();
        }
    }

    /// A key typed: the typing's undo step begun, or carried on.
    fn start_typing(mut self, live: &crate::live::Live) {
        if self.typing.peek().is_none() {
            live.project.begin_group();
        }
        self.typing.set(Some(web_time::Instant::now()));
    }

    /// The typing's undo step ended (anything else done, a pause).
    pub fn stop_typing(mut self) {
        if self.typing.peek().is_some() {
            self.typing.set(None);
            if let Some(live) = self.live.peek().as_ref() {
                live.project.end_group();
            }
        }
    }

    /// The typing's step ended when the last key was a while ago.
    pub fn pause_typing(self) {
        let last = *self.typing.peek();
        if last.is_some_and(|last| last.elapsed() >= TYPING_PAUSE) {
            self.stop_typing();
        }
    }

    /// Our last step undone, or the last undone done again: the document's
    /// own undo, each person's own steps.
    fn history(self, history: project::HistoryAction) -> Option<String> {
        let Some(live) = self.live.peek().clone() else {
            return Some(
                self.document_note()
                    .unwrap_or_else(|| "No undo here: this chart has no document".to_owned()),
            );
        };
        self.flush_typed();
        self.stop_typing();
        let barred = (live.barred)();
        if barred.is_some() {
            return barred;
        }
        let before = self.chart.peek().revision;
        let refused = live.project.execute(project::ProjectAction::History(history)).err();
        self.follow(&live);
        self.read_page();
        if self.chart.peek().revision != before {
            self.save();
        }
        refused.map(|why| why.to_string())
    }

    /// What isn't as it should be with the chart's document, said on the
    /// page from when it's opened: there is none, or no one else can join it.
    #[must_use]
    pub fn document_note(self) -> Option<String> {
        if let Some(why) = self.without.read().as_ref() {
            return Some(format!("No undo and no sharing for this chart: {why}"));
        }
        let live = self.live.read();
        let why = live.as_ref()?.unshared.as_ref()?;
        Some(format!("Open here alone, not shared with your other windows: {why}"))
    }

    /// Where we are in the chart (the page's selection, the text's
    /// caret), said to everyone else on it.
    pub fn say_where(mut self) {
        let Some(live) = self.live.peek().clone() else { return };
        let selected = crate::live::selection_of(self.page.peek().selected);
        let caret = {
            let range = self.editor.peek().selection.primary();
            Some(session::chart_presence::TextRange {
                from: u32::try_from(range.from()).unwrap_or(u32::MAX),
                to: u32::try_from(range.to()).unwrap_or(u32::MAX),
            })
        };
        let pointer = *self.pointer.peek();
        self.pointed.set(pointer);
        live.say(session::chart_presence::ChartPresence { selected, caret, pointer });
    }

    /// Our pointer over the page (the bar it's nearest, how far across and
    /// down it), or off it: kept, and said with the next presence
    /// ([`Keyflow::say_pointer`]).
    pub fn point(self, at: Option<(u32, f64, f64)>) {
        let at = at.map(|(bar, across, down)| session::chart_presence::ChartPointer {
            bar,
            across: (across * 1000.0).round() as i32,
            down: (down * 1000.0).round() as i32,
        });
        let mut pointer = self.pointer;
        if *pointer.peek() != at {
            pointer.set(at);
        }
    }

    /// Our pointer said, when it moved since it was last said: at the
    /// window's pace, never a frame each mouse move.
    pub fn say_pointer(self) {
        if *self.pointer.peek() != *self.pointed.peek() {
            self.say_where();
        }
    }

    /// Who else is on the chart, heard again; set when it changed.
    pub fn hear_others(mut self) {
        let Some(live) = self.live.peek().clone() else { return };
        let others = live.others();
        if *self.others.peek() != others {
            self.others.set(others);
        }
    }
}

/// A new chart's text: C major at 120 in 4/4, and a verse of four empty bars
/// (a bar's rest) to write over. No title: nobody has named it.
#[must_use]
pub fn new_chart_text() -> String {
    "#C 120bpm 4/4\n\nVS 4\nr1\nr1\nr1\nr1\n".to_owned()
}

/// A snippet's file name: its name in lower case, words joined by `-`
/// (`harbor-lights-bars-3-6.snippet.kf`), numbered when taken.
#[must_use]
pub fn snippet_file(name: &str, n: u32) -> String {
    let slug: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    let slug = if slug.is_empty() { "snippet".to_owned() } else { slug.join("-") };
    if n <= 1 {
        format!("{slug}.snippet.kf")
    } else {
        format!("{slug}-{n}.snippet.kf")
    }
}

/// Whether the page has something of its own to say, going from `before` to
/// `now`: something selected, or note input moved on. The pointer passing
/// over the chart isn't, nor a chart just opened.
pub(crate) fn speaks(before: &PageState, now: &PageState) -> bool {
    let moved = before.input != now.input || before.selected != now.selected;
    let busy = now.selected != notation_view::gesture::Selected::Nothing || now.input.mode != keyflow_lang::edit::Mode::Normal;
    moved && busy
}

/// `page`'s tempo as it's printed, in the note its meter counts: what the
/// palette's tempo change starts from.
pub(crate) fn tempo_counted(page: &chart::ChartPage) -> u32 {
    page.tempo.map_or(120, |bpm| {
        let note = app_frame::song::NoteValue::counted_in(page.meter.0.into(), page.meter.1.into());
        app_frame::song::shown_bpm(bpm, note).round() as u32
    })
}

/// Whether key `name` moves the caret of a text, or deletes at it.
fn is_carets(name: &str) -> bool {
    name.starts_with("Arrow") || matches!(name, "Home" | "End" | "PageUp" | "PageDown" | "Backspace" | "Delete" | "Enter")
}
