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
    /// The chart whose name is being asked for ([`crate::naming`]), if one is.
    pub naming: Signal<Option<crate::naming::Naming>>,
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
    /// The mix: 0 the reference alone, 1 the piano alone, both in the middle.
    pub mix: Signal<f32>,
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
    /// Whether the open chart's changes are kept (the app tells it as it writes).
    pub saving: Signal<Saving>,
    /// What the last Import did: Home says it ([`crate::import`]).
    pub imports: Signal<crate::import::Imports>,
    /// The chart's shared document and who else is on it; none: a chart
    /// edited here alone, with no undo (a test's, a build with no document).
    pub live: Signal<Option<crate::live::Live>>,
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

/// What makes a chart's document: none, it couldn't be had.
pub type Opens = dyn Fn(&Entry) -> Option<crate::live::Live>;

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
        let home_first = supply.as_ref().is_some_and(|supply| supply.home_first);
        let first = open
            .or_else(|| library.first().cloned().filter(|_| !home_first))
            .filter(|entry| !entry.unread);
        let live = first.as_ref().zip(opener.as_ref()).and_then(|(entry, opener)| (opener.0)(entry));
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
            naming: Signal::new(None),
            menu: Signal::new(None),
            viewport: Signal::new(None),
            sheet: Signal::new(None),
            bare: Signal::new(true),
            touch: Signal::new(crate::touch_edit::Touch::default()),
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
            mix: Signal::new(0.5),
            marking: Signal::default(),
            pen: Signal::default(),
            last_pen: Signal::default(),
            practising: Signal::default(),
            practices: Signal::default(),
            has_reference: Signal::new(false),
            has_melody: Signal::new(false),
            section_bars: Signal::new(8),
            clipboard: Signal::new(None),
            selecting: Signal::new(None),
            tempo_mark: Signal::new(last_page.tempo.map_or(120, |bpm| {
                let note = app_frame::song::NoteValue::counted_in(last_page.meter.0.into(), last_page.meter.1.into());
                app_frame::song::shown_bpm(bpm, note).round() as u32
            })),
            agreed: Signal::new(buffer.doc.to_string()),
            text_picked: Signal::new(Vec::new()),
            editor: Signal::new(buffer),
            // Until the text is pressed: the page's keys work from the start.
            text_focused: Signal::new(false),
            keys_asked: Signal::new(0),
            text_hover: Signal::new(None),
            library: Signal::new(library),
            last_page: Signal::new(last_page),
            saved,
            supply: Signal::new(supply),
            opening: Signal::new(Opening::Idle),
            saving: Signal::new(Saving::Idle),
            imports: Signal::new(crate::import::Imports::default()),
            seen: Signal::new(live.as_ref().map_or(0, crate::live::Live::changed)),
            live: Signal::new(live),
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
        if self.spaces.read().current().id == SpaceId::Home.id() {
            SpaceId::Home
        } else {
            SpaceId::Chart
        }
    }

    /// `action` done: the toolbar's, the palette's, a key's, an agent's.
    pub fn run(mut self, action: Action) {
        self.flush_typed();
        self.note.set(None);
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
                Action::CutNotes if !self.on_notes() && !self.on_symbol() => Some("Select the notes or chord to cut".to_owned()),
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
                Action::Repeat => self.repeat().err(),
                Action::LongRest => self.long_rest().err(),
                Action::Transpose(by) => self.transpose(by).err(),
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
                // Made once it has a name ([`Keyflow::new_chart`]).
                Action::NewChart => {
                    self.naming.set(Some(crate::naming::Naming::New));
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
                // With the pen out they're the marks' steps.
                Action::Undo | Action::Redo if self.pen.peek().is_some() => {
                    self.step_marks(action == Action::Undo);
                    None
                }
                Action::Undo => self.history(project::HistoryAction::Undo),
                Action::Redo => self.history(project::HistoryAction::Redo),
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
            return Some("This chart isn't a song's: open its session to change its structure".to_owned());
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
        refused.map_or(Ok(()), |why| Err(why.to_string()))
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
        let after = self
            .selected_section()
            .unwrap_or_else(|| u32::try_from(self.last_page.peek().sections.len()).unwrap_or(0));
        let bars = *self.section_bars.peek();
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
