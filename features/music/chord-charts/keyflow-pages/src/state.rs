//! The window's state, in context for every part: the chart open, the
//! spaces and their slots, where the page's editing is, and the library.
//! Every button and key goes through [`Keyflow::run`].

use app_frame::slots::Spaces;
use dioxus::prelude::*;
use notation_view::{PageState, WindowKeys};

use crate::actions::{Action, Does, SpaceId};
use crate::chart::OpenChart;
use crate::parts;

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
}

/// What the window holds, for its parts.
#[derive(Clone, Copy)]
pub struct Keyflow {
    pub chart: Signal<OpenChart>,
    pub spaces: Signal<Spaces>,
    /// Where the engraved page's editing is: what the toolbar lights.
    pub page: Signal<PageState>,
    /// The `?` sheet, open or not.
    pub help: Signal<bool>,
    /// The Text panel's hints on (off at first: they get in the way).
    pub hints: Signal<bool>,
    /// What plays the chart (the app's piano); none: silent.
    pub player: Signal<Option<crate::playback::Player>>,
    /// Where the playhead is, seconds, while playing; -1 stopped.
    pub playhead: Signal<f64>,
    /// Where playing starts again, seconds: where it last stopped, or a
    /// bar pressed while stopped.
    pub resume: Signal<f64>,
    /// The mix: 0 the reference alone, 1 the piano alone, both in the middle.
    pub mix: Signal<f32>,
    /// Whether the chart has a reference recording to mix with.
    pub has_reference: Signal<bool>,
    /// The tempo the palette's tempo change writes, beats a minute.
    pub tempo_mark: Signal<u32>,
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
    /// The page of the chart's text as it last read: what every part
    /// shows while the text is mid-edit and doesn't read.
    pub last_page: Signal<chart::ChartPage>,
    /// The chart's text, told when it changes (to save it).
    pub saved: Option<EventHandler<OpenChart>>,
    keys: Signal<WindowKeys>,
}

impl Keyflow {
    /// The window's state, made once in its root, over `library`, opening
    /// `open` (or the library's first chart) on the chart space.
    pub fn new(library: Vec<Entry>, open: Option<Entry>, saved: Option<EventHandler<OpenChart>>, player: Option<crate::playback::Player>) -> Keyflow {
        let first = open.or_else(|| library.first().cloned());
        let chart = first.as_ref().map_or_else(|| OpenChart::new("Untitled", ""), Entry::opened);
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
            spaces: Signal::new(spaces),
            page: Signal::new(PageState::default()),
            help: Signal::new(false),
            hints: Signal::new(false),
            said: Signal::new(None),
            note: Signal::new(None),
            player: Signal::new(player),
            playhead: Signal::new(-1.0),
            resume: Signal::new(0.0),
            mix: Signal::new(0.5),
            has_reference: Signal::new(false),
            tempo_mark: Signal::new(last_page.tempo.map_or(120, |bpm| bpm.round() as u32)),
            editor: Signal::new(buffer),
            text_hover: Signal::new(None),
            library: Signal::new(library),
            last_page: Signal::new(last_page),
            saved,
            keys: Signal::new(WindowKeys::default()),
        }
    }

    /// The keys handed to the engraved page: what the window runs its actions through.
    #[must_use]
    pub fn keys(&self) -> WindowKeys {
        self.keys.peek().clone()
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
        self.note.set(None);
        let said = match action.does() {
            Does::Page(view) => {
                self.go(SpaceId::Chart);
                self.keys.peek().run(view).err()
            }
            Does::Slots(slots) => self
                .spaces
                .write()
                .apply(slots, &parts::registry())
                .err()
                .map(|why| why.to_string()),
            Does::Own => match action {
                Action::Space(space) => {
                    self.go(space);
                    None
                }
                Action::Degree(degree) => self.write_degree(degree).err(),
                Action::Mark(mark) => self.mark(mark).err(),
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
                Action::Play => self.play(),
                Action::Stop => self.stop(),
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
        let page = self.chart.peek().page()?;
        let key = page
            .key
            .as_deref()
            .and_then(crate::theory::Key::read)
            .ok_or("the chart has no key")?;
        let (chord, _) = key
            .chords()
            .get(usize::from(degree.max(1) - 1))
            .cloned()
            .ok_or("a degree is 1 to 7")?;
        let (bar, beat) = match self.page.peek().selected {
            notation_view::gesture::Selected::Beat { bar, beat } => (bar, beat),
            notation_view::gesture::Selected::Bar(bar) => (bar, 1),
            _ => return Err("Press a beat to put the chord there".to_owned()),
        };
        let mut refused = None;
        self.change(|chart| refused = chart.apply(&chart::ChartAction::SetChord { bar, beat, chord }).err());
        refused.map_or(Ok(()), |why| Err(why.to_string()))
    }

    /// `mark` on the selected bar, or off it when it's there. A range of
    /// bars repeated: its start and its end.
    fn mark(self, mark: crate::actions::Mark) -> Result<(), String> {
        use chart::{BarMark, ChartAction};
        use notation_view::gesture::Selected;
        let (from, to) = match self.page.peek().selected {
            Selected::Beat { bar, .. } | Selected::Bar(bar) => (bar, bar),
            Selected::Bars { from, to } => (from.min(to), from.max(to)),
            Selected::Section(_) | Selected::Nothing => return Err("Select a bar to mark".to_owned()),
        };
        let written = mark.bar_mark(*self.tempo_mark.peek());
        let bar = if matches!(written, BarMark::RepeatEnd { .. }) { to } else { from };
        let on = !mark.on(&chart_editing::bar_marks(&self.chart.peek().text, bar));
        let mut actions = vec![ChartAction::SetBarMark { bar, mark: written.clone(), on }];
        if on && from != to {
            match written {
                BarMark::RepeatStart => actions.push(ChartAction::SetBarMark { bar: to, mark: BarMark::RepeatEnd { times: 2 }, on }),
                BarMark::RepeatEnd { .. } => actions.push(ChartAction::SetBarMark { bar: from, mark: BarMark::RepeatStart, on }),
                BarMark::Dynamic { .. } | BarMark::Tempo { .. } | BarMark::Meter { .. } | BarMark::Ending { .. } | BarMark::Navigation { .. } => {}
            }
        }
        let mut refused = None;
        self.change(|chart| refused = actions.iter().find_map(|action| chart.apply(action).err()));
        refused.map_or(Ok(()), |why| Err(why.to_string()))
    }

    /// Play from the selected bar, else from where it last stopped; while
    /// playing, stop (the playhead stays). Why it can't be heard (no sound
    /// card, the piano still loading) is a note: it plays all the same.
    fn play(self) -> Option<String> {
        let Some(player) = self.player.peek().clone() else {
            return Some("No sound here: Keyflow's piano plays in the desktop app".to_owned());
        };
        if *self.playhead.peek() >= 0.0 {
            return self.stop();
        }
        let from = self
            .selected_bars()
            .and_then(|(bar, _)| self.last_page.peek().bar(bar).and_then(|bar| bar.plays.first().map(|(start, _)| *start)))
            .unwrap_or(*self.resume.peek());
        player.0.play(from);
        let (mut playhead, mut note) = (self.playhead, self.note);
        playhead.set(from);
        // Playing all the same (the page follows): news, not a refusal.
        note.set(player.0.silent());
        None
    }

    /// Stop; the playhead stays where it stopped, to play on from there.
    fn stop(self) -> Option<String> {
        let player = self.player.peek().clone()?;
        player.0.stop();
        let (mut playhead, mut resume) = (self.playhead, self.resume);
        let at = *playhead.peek();
        if at >= 0.0 {
            resume.set(at);
        }
        playhead.set(-1.0);
        None
    }

    /// The mix set (held to 0..=1) and heard from the next block.
    pub fn set_mix(self, piano: f32) {
        let piano = (piano.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        let mut mix = self.mix;
        mix.set(piano);
        if let Some(player) = self.player.peek().clone() {
            player.0.mix(piano);
        }
    }

    /// A bar pressed on the page, `seconds` the time it plays: played from
    /// there while playing, else played from there next.
    pub fn seek(self, seconds: f64) {
        let mut resume = self.resume;
        resume.set(seconds);
        if *self.playhead.peek() >= 0.0
            && let Some(player) = self.player.peek().clone()
        {
            player.0.play(seconds);
        }
    }

    /// The library's snippets, in its order: what the palette offers,
    /// numbered from 1.
    #[must_use]
    pub fn snippets(&self) -> Vec<Entry> {
        self.library.read().iter().filter(|entry| entry.snippet).cloned().collect()
    }

    /// The selected bars, first to last.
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
        let (from, to) = self.selected_bars().ok_or("Select the bars to keep as a snippet")?;
        let chart = self.chart.peek().clone();
        if chart.snippet {
            return Err("This is a snippet already".to_owned());
        }
        let folder = std::path::Path::new(&chart.from)
            .parent()
            .filter(|folder| !chart.from.is_empty() && !folder.as_os_str().is_empty())
            .map(std::path::Path::to_path_buf)
            .ok_or("Open a chart from a file: its snippets are kept next to it")?;
        let bars = if from == to { format!("bar {from}") } else { format!("bars {from}–{to}") };
        let name = format!("{} {bars}", chart.title);
        let text = chart_editing::snippet_of(&chart.text, from, to, &name).map_err(|why| why.to_string())?;
        let taken: Vec<String> = self.library.peek().iter().map(|entry| entry.from.clone()).collect();
        let path = (1..)
            .map(|n| folder.join(snippet_file(&name, n)))
            .find(|path| !taken.contains(&path.display().to_string()) && !path.exists())
            .expect("a name not taken yet");
        let entry = Entry { title: name.clone(), from: path.display().to_string(), text, song: None, snippet: true };
        if let Some(saved) = self.saved {
            saved.call(OpenChart { revision: 1, ..entry.opened() });
        }
        let mut library = self.library;
        library.write().push(entry);
        Ok(format!("Kept as a snippet: {name}"))
    }

    /// Snippet `n` (from 1) written over the bars from the selected one.
    fn insert_snippet(self, n: u8) -> Result<(), String> {
        let snippet = self.snippets().into_iter().nth(usize::from(n.max(1) - 1)).ok_or_else(|| format!("There's no snippet {n}"))?;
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
        if let Some(action) = Action::for_window_key(name, ctrl, alt, shift) {
            self.run(action);
            return true;
        }
        if self.space() != SpaceId::Chart {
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

    fn go(&mut self, space: SpaceId) {
        if self.space() != space {
            self.spaces.write().go(space.id());
        }
    }

    /// The page read again from the chart's text; kept as it was when the
    /// text doesn't read.
    fn read_page(mut self) {
        if let Ok(page) = self.chart.peek().page()
            && *self.last_page.peek() != page
        {
            self.last_page.set(page);
        }
    }

    /// `entry` opened on the chart space.
    pub fn open(mut self, entry: &Entry) {
        self.chart.set(entry.opened());
        self.last_page.set(self.chart.peek().page().unwrap_or_default());
        self.go(SpaceId::Chart);
    }

    /// The chart changed by `change`, and told to `saved`.
    /// The chart's tempo or meter as the control bar's display asks: its
    /// header line rewritten. A song's are its tempo map's, Session's.
    pub fn set_header(self, tempo: Option<f64>, meter: Option<(u16, u16)>) {
        let said = if self.chart.peek().song.is_some() {
            Some("The song's tempo and meter are its tempo map's: change them in Session".to_owned())
        } else {
            // Read, then let go before the change writes.
            let rewritten = crate::chart::with_header(&self.chart.peek().text, tempo, meter);
            match rewritten {
                Some(text) => {
                    self.change(|chart| chart.type_text(text));
                    None
                }
                None => Some("The chart has no title line to put a tempo under".to_owned()),
            }
        };
        let mut told = self.said;
        told.set(said);
    }

    /// The chart's key from its first bar, as typed in the display (`F#m`).
    pub fn set_key(self, key: String) {
        let mut refused = None;
        self.change(|chart| refused = chart.apply(&chart::ChartAction::SetKey { bar: 1, key }).err());
        let mut told = self.said;
        told.set(refused.map(|why| why.to_string()));
    }

    pub fn change(mut self, change: impl FnOnce(&mut OpenChart)) {
        let before = self.chart.peek().revision;
        change(&mut self.chart.write());
        self.read_page();
        if self.chart.peek().revision != before
            && let Some(saved) = self.saved
        {
            saved.call(self.chart.peek().clone());
        }
    }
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
    if n <= 1 { format!("{slug}.snippet.kf") } else { format!("{slug}-{n}.snippet.kf") }
}
