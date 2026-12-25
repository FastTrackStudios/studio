//! The chart open in Keyflow, read as the page the engraved view draws and
//! edited by the same rule Session's chart is. Typed text is kept whether
//! it reads or not; what doesn't read is said by line, for the Text panel.
//!
//! - **A chart alone** (a `.kf`): its text is the chart.
//! - **A song's chart** (a `.session`): the song is the truth. Its chart is
//!   the typed document (`session_chart`), its sections the song's
//!   regions, its bars timed on the song's tempo map; an edit is the
//!   song's own actions, and saving writes the song.

use chart::{ChartAction, ChartPage, ChartRefusal};
use keyflow_lang::text::ide::{Severity, analyze};
use tempo_map::{TempoMap, TimeSignature};

/// A chart open for editing.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenChart {
    /// What it's called when the chart doesn't say.
    pub title: String,
    /// The chart as Keyflow text.
    pub text: String,
    /// Counts every change: the page's geometry is read again on each.
    pub revision: u64,
    /// The song it's the chart of, when it came from a session.
    pub song: Option<Box<project::ProjectState>>,
    /// Where it came from (a file's path), where it's saved.
    pub from: String,
    /// A snippet (a few bars kept to drop into charts), engraved
    /// content-sized, not on a page.
    pub snippet: bool,
    /// A song's chart: the song's actions its edits since the last
    /// [`OpenChart::take_actions`] made, for the shared document (each
    /// edit is done here too, so the chart reads at once).
    pub actions: Vec<project::ProjectAction>,
    /// A song's chart whose typed text doesn't read, or heads a section with
    /// no bars yet, so the song hasn't taken it: the text as the song has it. The typed text is nowhere
    /// but here until it reads.
    pub untaken: Option<String>,
}

/// `song`'s typed chart as text; none: empty.
fn text_of_song(song: &project::ProjectState) -> String {
    session_chart::open(song)
        .map(|document| session_chart::text_of(song, &document))
        .unwrap_or_default()
}

/// How many sections `text` heads with no name of their own. A song names
/// a section by its region, and one with no bars has none: a heading typed
/// before its first bar would come back as `[Section]`.
fn nameless(text: &str) -> usize {
    text.lines().filter(|line| line.starts_with("[Section]")).count()
}

/// The first section `text` heads and writes no bar under: its heading's
/// line, and its name.
fn barless(text: &str) -> Option<(u32, String)> {
    let read = chart_document_text::read(text, &mut || 0).ok()?;
    let at = read
        .document
        .sections
        .iter()
        .position(|section| read.document.bars_of(section).is_empty())?;
    let number = u32::try_from(at + 1).ok()?;
    let places = chart_document_text::places(text).ok()?;
    let heading = places
        .iter()
        .find(|place| place.what == chart_document_text::Placed::Section { section: number })?;
    Some((line_of(text, heading.start), read.names.get(at)?.clone()))
}

/// Why the page's edits wait: they're made on the song, and would put the
/// song's text over what was typed.
const MEND_FIRST: &str = "A line in the text doesn't read: mend it first";

/// Something in the text that doesn't read, or should be looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// From 1.
    pub line: u32,
    pub message: String,
    /// An error: the chart doesn't read until it's fixed. Else a warning.
    pub error: bool,
}

impl OpenChart {
    #[must_use]
    pub fn new(title: impl Into<String>, text: impl Into<String>) -> OpenChart {
        OpenChart {
            title: title.into(),
            text: text.into(),
            revision: 0,
            song: None,
            from: String::new(),
            snippet: false,
            actions: Vec::new(),
            untaken: None,
        }
    }

    /// The chart of `song` (a session), as its typed chart writes it.
    #[must_use]
    pub fn of_song(title: impl Into<String>, song: project::ProjectState) -> OpenChart {
        let text = text_of_song(&song);
        OpenChart {
            title: title.into(),
            text,
            revision: 0,
            song: Some(Box::new(song)),
            from: String::new(),
            snippet: false,
            actions: Vec::new(),
            untaken: None,
        }
    }

    /// The tempo map its bars are timed on: the one the chart is laid out
    /// on as a song, every tempo and meter change in it (a chart alone;
    /// joined, the song's).
    #[must_use]
    pub fn tempo(&self) -> TempoMap {
        if let Some(song) = &self.song {
            return song.tempo.clone();
        }
        if let Ok(layout) = chart_apply::layout(&self.text) {
            return layout.tempo;
        }
        let (bpm, (numerator, denominator)) = chart_editing::opening_of(&self.text).unwrap_or((None, (4, 4)));
        let bpm = bpm.unwrap_or(120.0);
        TempoMap::constant(
            bpm,
            TimeSignature {
                numerator: numerator.into(),
                denominator: denominator.into(),
            },
        )
    }

    /// The page the engraved view draws.
    ///
    /// # Errors
    ///
    /// The text doesn't read, as the parser says.
    pub fn page(&self) -> Result<ChartPage, String> {
        chart_editing::page_of(&self.text, &self.tempo(), &self.title)
    }

    /// `action` done to the chart: the engraved view's edits, the palette's.
    ///
    /// # Errors
    ///
    /// The rule refused it (no such bar, not a chord…); nothing changed.
    pub fn apply(&mut self, action: &ChartAction) -> Result<(), ChartRefusal> {
        if self.untaken.is_some() {
            return Err(ChartRefusal::does_not_read(MEND_FIRST));
        }
        // A bar added or taken out of a song's chart changes its structure:
        // the song moves with it (items whole, never spliced).
        if self.song.is_some()
            && let Some(edits) = self.as_structure(action)?
        {
            return self.bars_changed(action, &edits);
        }
        if let Some(song) = &self.song {
            let actions = session_chart::edit(song, action)?;
            self.actions.extend(actions.iter().cloned());
            let after = song
                .apply_all(&actions)
                .map_err(|why| ChartRefusal::does_not_read(why.to_string()))?;
            let text = text_of_song(&after);
            self.song = Some(Box::new(after));
            self.text = text;
            self.revision += 1;
            return Ok(());
        }
        let text = chart_editing::edit_text(&self.text, action)?;
        if text != self.text {
            self.text = text;
            self.revision += 1;
        }
        Ok(())
    }

    /// `actions` done to the chart one after another, or none of them.
    ///
    /// # Errors
    ///
    /// The first one the rule refused; the chart is as it was.
    pub fn apply_all(&mut self, actions: &[ChartAction]) -> Result<(), ChartRefusal> {
        let [one] = actions else {
            let mut done = self.clone();
            actions.iter().try_for_each(|action| done.apply(action))?;
            *self = done;
            return Ok(());
        };
        self.apply(one)
    }

    /// Where page bar `bar` (from 1) is: its section's region and its
    /// place in the section (from 0), on the song's typed chart.
    #[must_use]
    pub fn place_of(&self, bar: u32) -> Option<(marker::MarkId, u32)> {
        let song = self.song.as_ref()?;
        let chart = session_chart::open(song)?;
        let mut first = 1;
        for section in &chart.sections {
            let count = u32::try_from(chart.bars_of(section).len()).unwrap_or(u32::MAX);
            if bar < first + count {
                return Some((section.region, bar - first));
            }
            first += count;
        }
        None
    }

    /// The region of page section `section` (from 1).
    #[must_use]
    pub fn region_of(&self, section: u32) -> Option<marker::MarkId> {
        let song = self.song.as_ref()?;
        session_chart::open(song)?
            .sections
            .get(section.checked_sub(1)? as usize)
            .map(|s| s.region)
    }

    /// `action`, which adds or takes out bars, done to the song: its
    /// structure changed by `edits` (its audio moves with it), then the
    /// chart's text as the edit writes it, or neither.
    fn bars_changed(&mut self, action: &ChartAction, edits: &[session_chart::structure::SongEdit]) -> Result<(), ChartRefusal> {
        let linked = edits
            .iter()
            .any(|edit| matches!(edit, session_chart::structure::SongEdit::Resize { region, .. } if self.is_linked(*region)));
        // A linked section's bars are written once for all of them: the
        // structure's own edit changes them there.
        let text = if linked {
            None
        } else {
            Some(chart_editing::edit_text(&self.text, action)?)
        };
        let mut next = self.clone();
        for edit in edits {
            next.structure(edit)
                .map_err(|why| ChartRefusal::CannotEdit { bar: bar_of(action), why })?;
        }
        match (text, action) {
            (Some(text), _) => next.apply(&ChartAction::SetChartText { text })?,
            (None, ChartAction::InsertBars { before, bars }) if !bars.trim().is_empty() => {
                next.apply(&ChartAction::WriteBars {
                    bar: *before,
                    bars: bars.clone(),
                })?;
            }
            _ => {}
        }
        next.revision = self.revision + 1;
        *self = next;
        Ok(())
    }

    fn is_linked(&self, region: marker::MarkId) -> bool {
        let chart = self.song.as_ref().and_then(|song| session_chart::open(song));
        chart.is_some_and(|chart| {
            chart
                .sections
                .iter()
                .any(|section| section.region == region && section.link.is_some())
        })
    }

    /// `action` as changes to the song's structure, one after another, when
    /// it is one.
    fn as_structure(&self, action: &ChartAction) -> Result<Option<Vec<session_chart::structure::SongEdit>>, ChartRefusal> {
        use session_chart::structure::SongEdit;
        let resize = |bar: u32, past: u32, bars: i32| {
            self.place_of(bar).map(|(region, at)| {
                vec![SongEdit::Resize {
                    region,
                    at: at + past,
                    bars,
                }]
            })
        };
        Ok(match action {
            ChartAction::AddBar { after: 0 } => resize(1, 0, 1),
            ChartAction::AddBar { after } => resize(*after, 1, 1),
            ChartAction::InsertBars { before, bars } => {
                resize(*before, 0, i32::try_from(chart_editing::bars_put(bars)).unwrap_or(i32::MAX))
            }
            ChartAction::RemoveBar { bar } => resize(*bar, 0, -1),
            ChartAction::RemoveBars { from, to } => self.sections_without((*from).min(*to), (*from).max(*to))?,
            ChartAction::SetChord { .. }
            | ChartAction::SetPickup { .. }
            | ChartAction::SetRest { .. }
            | ChartAction::CarryOver { .. }
            | ChartAction::SetPush { .. }
            | ChartAction::NameSection { .. }
            | ChartAction::MoveSection { .. }
            | ChartAction::SetKey { .. }
            | ChartAction::TransposeChart { .. }
            | ChartAction::TransposeChartTo { .. }
            | ChartAction::SetLyric { .. }
            | ChartAction::SetSyllables { .. }
            | ChartAction::SetBarMark { .. }
            | ChartAction::SetCue { .. }
            | ChartAction::SetArticulation { .. }
            | ChartAction::AddSection { .. }
            | ChartAction::SetHeader { .. }
            | ChartAction::WriteBars { .. }
            | ChartAction::SetChartText { .. } => None,
        })
    }

    /// The song's sections without bars `from` to `to`, from the last: one
    /// with none left goes.
    fn sections_without(&self, from: u32, to: u32) -> Result<Option<Vec<session_chart::structure::SongEdit>>, ChartRefusal> {
        use session_chart::structure::SongEdit;
        let Some(chart) = self.song.as_ref().and_then(|song| session_chart::open(song)) else {
            return Ok(None);
        };
        let mut edits = Vec::new();
        let (mut first, mut shrunk) = (1, false);
        for section in &chart.sections {
            let count = u32::try_from(chart.bars_of(section).len()).unwrap_or(u32::MAX);
            let (start, end) = (from.max(first), to.min(first + count - 1));
            if start <= end {
                let bars = end - start + 1;
                if bars == count {
                    edits.push(SongEdit::Remove { region: section.region });
                } else {
                    shrunk |= section.link.is_some();
                    edits.push(SongEdit::Resize {
                        region: section.region,
                        at: start - first,
                        bars: -i32::try_from(bars).unwrap_or(i32::MAX),
                    });
                }
            }
            first += count;
        }
        if shrunk && edits.len() > 1 {
            return Err(ChartRefusal::CannotEdit {
                bar: from,
                why: "one of the sections is linked to another: take its bars out on their own".to_owned(),
            });
        }
        edits.reverse();
        Ok(Some(edits))
    }

    /// `edit` done to the song: its structure, its items and its typed
    /// chart, one step. What needs a look (an item across a changed
    /// boundary), said back.
    ///
    /// # Errors
    ///
    /// A chart alone (no song), or the edit's refusal, in words.
    pub fn structure(&mut self, edit: &session_chart::structure::SongEdit) -> Result<Vec<String>, String> {
        let song = self.song.as_ref().ok_or("a chart alone has no song to change: open its session")?;
        if self.untaken.is_some() {
            return Err(MEND_FIRST.to_owned());
        }
        let done = session_chart::structure::edit(song, edit).map_err(|why| why.to_string())?;
        self.actions.extend(done.actions);
        let after = done.song;
        self.text = text_of_song(&after);
        self.song = Some(Box::new(after));
        self.revision += 1;
        Ok(short_note(done.needs_a_look.into_iter().map(|look| look.why)))
    }

    /// A song's tempo and meter at its start set (one step): its map's own
    /// actions, then its sections and markers kept on their bars
    /// ([`crate::retime`]). A chart alone's are its header line.
    ///
    /// # Errors
    ///
    /// In words, nothing changed: see [`crate::retime::retime`].
    pub fn set_tempo(&mut self, tempo: Option<f64>, meter: Option<(u16, u16)>) -> Result<(), String> {
        let Some(song) = &self.song else {
            let text = with_header(&self.text, tempo, meter).ok_or("The chart has no title line to put a tempo under")?;
            self.type_text(text);
            return Ok(());
        };
        if self.untaken.is_some() {
            return Err(MEND_FIRST.to_owned());
        }
        let Some(retimed) = crate::retime::retime(song, &self.text, tempo, meter)? else {
            return Ok(());
        };
        self.actions.extend(retimed.actions);
        self.text = text_of_song(&retimed.song);
        self.song = Some(Box::new(retimed.song));
        self.revision += 1;
        Ok(())
    }

    /// The song's actions the edits since the last take made: what goes
    /// to the shared document. A chart alone's edits are its text.
    pub fn take_actions(&mut self) -> Vec<project::ProjectAction> {
        std::mem::take(&mut self.actions)
    }

    /// The chart as the shared document `state` has it: a song's chart its
    /// typed chart's text, a chart alone its text.
    pub fn follow(&mut self, state: &project::ProjectState) {
        let text = if self.song.is_some() {
            text_of_song(state)
        } else {
            state.chart.text.clone().unwrap_or_default()
        };
        if self.song.is_some() && self.song.as_deref() != Some(state) {
            self.song = Some(Box::new(state.clone()));
            self.revision += 1;
        }
        // What's typed and doesn't read yet stays, over what the song has now.
        let text = match self.untaken.take() {
            Some(had) => {
                let kept = crate::live::rebase(&had, &self.text, &text);
                self.untaken = (kept != text).then_some(text);
                kept
            }
            None => text,
        };
        if text != self.text {
            self.text = text;
            self.revision += 1;
        }
    }

    /// The Text panel's typing: kept as typed, read or not.
    pub fn type_text(&mut self, text: String) {
        if text != self.text {
            let mut taken = self.song.is_none();
            // A song's chart takes the text when it reads (its typed chart
            // read again, its ids kept); what's typed stays as typed.
            if let Some(song) = &self.song
                && chart_editing::page_of(&text, &song.tempo, &self.title).is_ok()
            {
                // Bars typed in or out of a section change the song's
                // structure first: its audio moves with it, never spliced.
                let resized = Self::resized_by_text(song, &text);
                if let Some((resized, mut actions)) = resized
                    && let Ok(edit) = session_chart::edit(&resized, &ChartAction::SetChartText { text: text.clone() })
                    && let Ok(after) = resized.apply_all(&edit)
                    && nameless(&text_of_song(&after)) <= nameless(&text)
                {
                    actions.extend(edit);
                    self.actions.extend(actions);
                    self.song = Some(Box::new(after));
                    taken = true;
                }
            }
            self.untaken = if taken {
                None
            } else {
                self.untaken.take().or_else(|| self.song.as_deref().map(text_of_song))
            };
            self.text = text;
            self.revision += 1;
        }
    }

    /// `song` with each section whose bar count `text` changes resized at
    /// its end (once a content: its linked sections follow it), by the
    /// structure's rules, and the actions that resized it. None: a resize
    /// the song refuses.
    fn resized_by_text(song: &project::ProjectState, text: &str) -> Option<(project::ProjectState, Vec<project::ProjectAction>)> {
        use session_chart::structure::SongEdit;
        let Some(had) = session_chart::open(song) else {
            return Some((song.clone(), Vec::new()));
        };
        let mut next = had.largest_id();
        let Ok(read) = chart_document_text::reread(text, &had, &mut || {
            next += 1;
            next
        }) else {
            return Some((song.clone(), Vec::new()));
        };
        // Sections added or taken out by a header typed: the text's own
        // laying for now; only bars within a section move the song here.
        if read.document.sections.len() != had.sections.len() {
            return Some((song.clone(), Vec::new()));
        }
        let mut resized = song.clone();
        let mut actions = Vec::new();
        let mut done_contents = Vec::new();
        for (was, now) in had.sections.iter().zip(&read.document.sections) {
            if let Some(link) = &was.link {
                if done_contents.contains(&link.content) {
                    continue;
                }
                done_contents.push(link.content);
            }
            let (old, new) = (had.bars_of(was).len(), read.document.bars_of(now).len());
            if old == new {
                continue;
            }
            let bars = i32::try_from(new).ok()? - i32::try_from(old).ok()?;
            let at = u32::try_from(if bars > 0 { old } else { new }).ok()?;
            let done = session_chart::structure::edit(
                &resized,
                &SongEdit::Resize {
                    region: was.region,
                    at,
                    bars,
                },
            )
            .ok()?;
            resized = resized.apply_all(&done.actions).ok()?;
            actions.extend(done.actions);
        }
        Some((resized, actions))
    }

    /// What doesn't read in the text, by line, errors first.
    #[must_use]
    pub fn problems(&self) -> Vec<Problem> {
        // A chart not written yet (a new one) has nothing wrong with it.
        if self.text.trim().is_empty() {
            return Vec::new();
        }
        let mut problems: Vec<Problem> = analyze(&self.text)
            .diagnostics
            .into_iter()
            .filter(|found| matches!(found.severity, Severity::Error | Severity::Warning))
            .map(|found| Problem {
                // From where it starts in the text: a whole-chart error says line 0.
                line: line_of(&self.text, found.range.start),
                message: found.message,
                error: found.severity == Severity::Error,
            })
            .collect();
        // What the page refuses (a section's bars against its header) the
        // forgiving analysis may not say: it's an error all the same.
        if let Err(why) = keyflow_lang::text::chart::read_chart(&self.text)
            && !problems.iter().any(|problem| problem.error && problem.message == why)
        {
            problems.push(Problem {
                line: section_line(&self.text, &why),
                message: why,
                error: true,
            });
        }
        // What the song waits for, when all of it reads.
        if self.untaken.is_some()
            && !problems.iter().any(|problem| problem.error)
            && let Some((line, name)) = barless(&self.text)
        {
            problems.push(Problem {
                line,
                message: format!("{name} has no bars yet"),
                error: true,
            });
        }
        problems.sort_by_key(|problem| (!problem.error, problem.line));
        problems
    }
}

/// The line (from 1) byte `at` of `text` is on.
fn line_of(text: &str, at: usize) -> u32 {
    let at = at.min(text.len());
    let before = text.get(..at).unwrap_or(text);
    u32::try_from(before.matches('\n').count() + 1).unwrap_or(u32::MAX)
}

/// Where the section a refusal names (`Intro is 5 bars as written, …`) is headed,
/// else line 1.
fn section_line(text: &str, why: &str) -> u32 {
    let named = why
        .split_once(" bars as written")
        .and_then(|(told, _)| told.rsplit_once(" is "))
        .map_or("", |(name, _)| name)
        .to_lowercase();
    let short = match named.as_str() {
        "intro" => "in",
        "verse" => "vs",
        "pre-chorus" | "prechorus" => "pre",
        "chorus" => "ch",
        "bridge" => "br",
        "instrumental" => "inst",
        "interlude" => "int",
        "outro" => "out",
        other => other,
    };
    text.lines()
        .position(|line| {
            let first = line.split_whitespace().next().unwrap_or_default().to_lowercase();
            !named.is_empty() && (first == short || first == named || line.to_lowercase().starts_with(&format!("[{named}")))
        })
        .map_or(1, |n| u32::try_from(n + 1).unwrap_or(u32::MAX))
}

/// What needs a look, short: each reason once, with how many items it is
/// ("crosses the start of POST-CH (3 items)").
pub(crate) fn short_note(whys: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut counted: Vec<(String, usize)> = Vec::new();
    for why in whys {
        match counted.iter_mut().find(|(had, _)| *had == why) {
            Some((_, count)) => *count += 1,
            None => counted.push((why, 1)),
        }
    }
    counted
        .into_iter()
        .map(|(why, count)| if count == 1 { why } else { format!("{why} ({count} items)") })
        .collect()
}

/// `text` with its header line (`bDm 160bpm 4/4`, under the title) saying
/// `tempo` and `meter` where given, the rest of it as written. None: the
/// chart has no title line to put one under.
#[must_use]
pub fn with_header(text: &str, tempo: Option<f64>, meter: Option<(u16, u16)>) -> Option<String> {
    let is_tempo = |word: &str| word.ends_with("bpm") && chord_chart::time::Tempo::parse_text(word).is_some();
    let is_meter = |word: &str| {
        word.split_once('/')
            .is_some_and(|(a, b)| a.parse::<u16>().is_ok() && b.parse::<u16>().is_ok())
    };
    let is_key = |word: &str| {
        let mut chars = word.chars();
        matches!(chars.next(), Some('#' | 'b')) && chars.next().is_some_and(|c| c.is_ascii_uppercase())
    };
    let head = |line: &str| {
        let words: Vec<&str> = line.split_whitespace().collect();
        !words.is_empty()
            && words
                .iter()
                .all(|w| is_tempo(w) || is_meter(w) || is_key(w) || chart::CLEFS.contains(w))
    };
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let title = lines.iter().position(|line| !line.trim().is_empty())?;
    // The header is among the lines under the title, before the first
    // blank one (a `Transcribed By …` line can come first).
    let found = lines
        .iter()
        .enumerate()
        .skip(title + 1)
        .take_while(|(_, line)| !line.trim().is_empty())
        .find(|(_, line)| head(line))
        .map(|(n, _)| n);
    let at = found.unwrap_or_else(|| {
        lines.insert(title + 1, String::new());
        title + 1
    });
    let mut words: Vec<String> = lines[at].split_whitespace().map(str::to_owned).collect();
    let mut put = |new: String, was: &dyn Fn(&str) -> bool| match words.iter().position(|w| was(w)) {
        Some(i) => words[i] = new,
        None => words.push(new),
    };
    if let Some((top, bottom)) = meter {
        put(format!("{top}/{bottom}"), &is_meter);
    }
    if let Some(tempo) = tempo.and_then(|bpm| chord_chart::time::Tempo::try_from_bpm(bpm).ok()) {
        // In the note its meter counts: `4.=72bpm` in 6/8.
        let counted = words.iter().find_map(|word| {
            let (top, bottom) = word.split_once('/')?;
            Some((top.parse::<u8>().ok()?, bottom.parse::<u8>().ok()?))
        });
        let at = words.iter().position(|word| is_tempo(word));
        let written = tempo.to_text(counted.unwrap_or((4, 4)));
        match at {
            Some(at) => words[at] = written,
            None => {
                let before = words.iter().position(|word| is_meter(word)).unwrap_or(words.len());
                words.insert(before, written);
            }
        }
    }
    lines[at] = words.join(" ");
    let mut out = lines.join("\n");
    if text.ends_with('\n') {
        out.push('\n');
    }
    Some(out)
}

/// The bar an edit that adds or takes out bars names.
fn bar_of(action: &ChartAction) -> u32 {
    match action {
        ChartAction::RemoveBar { bar }
        | ChartAction::RemoveBars { from: bar, .. }
        | ChartAction::InsertBars { before: bar, .. }
        | ChartAction::AddBar { after: bar } => *bar,
        _ => 1,
    }
}
