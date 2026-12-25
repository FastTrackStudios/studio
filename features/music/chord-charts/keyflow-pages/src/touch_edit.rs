//! Editing a chart by finger: what the bar at the foot is for ([`Pane`]),
//! when it is there, and the chords it writes. The bar itself is
//! [`crate::touch_bar`], its chords [`crate::chord_pad`], its keys
//! [`crate::piano`]; the page's own gestures are `notation_view::touch`.

use chart::{ChartAction, ChartPage, ChartViewAction, SlotKind};
use dioxus::prelude::*;
use keyflow_lang::edit::{Mode, chords};
use notation_view::PageState;
use notation_view::gesture::Selected;
use notation_view::touch::Aim;

use crate::actions::{Action, SpaceId};
use crate::chord_pad::{Pace, Wrote};
use crate::length_pad::Lengths;
use crate::state::Keyflow;

/// What a finger's tap on the page does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pane {
    /// Selects, to copy, move or mark.
    #[default]
    Select,
    /// Puts a note.
    Notes,
    /// Takes what is there in hand; the keys enter by length and degree.
    Duration,
    /// Keyflow's text typed where the cursor is.
    Text,
    /// Selects the beat the chord pad writes on.
    Chords,
    /// Selects what the next mark goes on.
    Marks,
}

impl Pane {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Pane::Select => "Select",
            Pane::Notes => "Notes",
            Pane::Duration => "Duration",
            Pane::Text => "Text",
            Pane::Chords => "Chords",
            Pane::Marks => "Marks",
        }
    }
}

/// The bar's last row, given over to one thing's choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choices {
    Tuplets,
    Articulations,
    /// Small notes before it, and how its head is drawn.
    Ornaments,
    Dynamics,
    /// What a bar is marked with: its feel, repeats and endings.
    Bar,
    /// A section put in.
    Section,
}

/// Editing by finger, as the window keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Touch {
    /// Chosen; none: the chart is read (a phone), or edited by mouse.
    pub pane: Option<Pane>,
    pub choices: Option<Choices>,
    pub piano: bool,
    /// A piano key joins the chord of the note before it.
    pub joins: bool,
    /// A tap selects from the selection to there.
    pub extends: bool,
    /// The next root is the bass.
    pub bass: bool,
    /// The bass was just chosen: a sign is put on it.
    pub under: bool,
    /// How far on the next chord goes.
    pub pace: Pace,
    /// The chord just written, while it's the one being shaped.
    pub wrote: Option<Wrote>,
    /// A note was placed since the notes' keys came up: the page is near.
    pub placed: bool,
    /// The mode's other keys, in the place of its first ones.
    pub rest: bool,
    /// Duration mode as it was last: kept from one chart to the next.
    pub lengths: Lengths,
    /// The next arrow in duration mode is an octave.
    pub octave: bool,
    /// Duration mode's chord qualities, in its switches' place, and which of
    /// their pages.
    pub qualities: Option<usize>,
    /// The list a key that turns has open.
    pub turning: Option<crate::turning::Open>,
    /// The palette gives its room to the chart on a tablet: from the first
    /// finger on the page until it's asked for.
    pub clears: bool,
}

impl Touch {
    /// What the bar is for: note input wherever it was started from; on a
    /// tablet it comes up for a selection a finger made.
    #[must_use]
    pub fn shown(self, phone: bool, page: &PageState) -> Option<Pane> {
        let entering = page.input.mode.is_input() && page.input.mode != Mode::Syntax;
        if phone && self.pane.is_none() {
            return None;
        }
        if !phone && !page.touched {
            // Duration mode's keys are pressed with a mouse too.
            return (entering && page.input.by_degree.is_some()).then_some(Pane::Duration);
        }
        match self.pane {
            _ if page.input.mode == Mode::Syntax => Some(Pane::Text),
            _ if entering && page.input.by_degree.is_some() => Some(Pane::Duration),
            _ if entering => Some(Pane::Notes),
            Some(pane @ (Pane::Chords | Pane::Marks | Pane::Duration | Pane::Text)) => Some(pane),
            Some(_) => Some(Pane::Select),
            None => (page.selected != Selected::Nothing).then_some(Pane::Select),
        }
    }
}

/// The bar the words are gone on with: the first of the tune just entered at
/// bar `entered`, back to where its words end; else the first of the tune
/// without any; else the first bar without any, or the first. `tune` says of
/// each bar, in order, whether it has notes of the melody.
#[must_use]
pub fn words_begin(page: &chart::ChartPage, tune: &[bool], entered: Option<u32>) -> Option<u32> {
    let bars: Vec<_> = page.sections.iter().flat_map(|section| &section.bars).collect();
    let bare = |n: usize| {
        bars.get(n)
            .is_some_and(|bar| bar.lyric.is_none() && bar.verses.is_empty() && bar.sung.is_empty())
    };
    let waits = |n: usize| bare(n) && tune.get(n).copied().unwrap_or_default();
    // The cursor stands in the bar entered, or at the start of the next.
    let at = entered.and_then(|number| bars.iter().position(|bar| bar.number == number));
    let last = at.and_then(|n| [Some(n), n.checked_sub(1)].into_iter().flatten().find(|n| waits(*n)));
    let first = last.map(|last| (0..=last).rev().take_while(|n| waits(*n)).last().unwrap_or(last));
    first
        .or_else(|| (0..bars.len()).find(|n| waits(*n)))
        .or_else(|| (0..bars.len()).find(|n| bare(*n)))
        .or(Some(0))
        .and_then(|n| bars.get(n))
        .map(|bar| bar.number)
}

/// Whether each bar of `text`, in order, has notes of the melody.
fn tune(text: &str) -> Vec<bool> {
    keyflow_lang::text::chart::read_document(text).map_or_else(
        |_| Vec::new(),
        |chart| {
            keyflow_lang::edit::input::bars(&chart)
                .iter()
                .map(|bar| bar.melodies.iter().any(|melody| !melody.cue && !melody.notes.is_empty()))
                .collect()
        },
    )
}

/// `symbol`'s quality with `pressed` put on, or taken off when it is on: a
/// whole quality in place of another, an extension over the seventh there is.
#[must_use]
pub fn quality(now: &str, pressed: &str) -> String {
    const ALTERED: [&str; 4] = ["b9", "#9", "#11", "b13"];
    // An alteration's own digits aren't the chord's number.
    let altered: Vec<&str> = ALTERED.into_iter().filter(|alter| now.contains(alter)).collect();
    let plain = altered.iter().fold(now.to_owned(), |now, alter| now.replace(alter, ""));
    let number = ["13", "11", "9", "7"]
        .into_iter()
        .find(|number| plain.contains(number) && !plain.contains("add"));
    match pressed {
        // The added ninth made a ninth chord.
        "9" | "11" | "13" if number.is_none() && plain.ends_with("add9") => format!("{}{pressed}", plain.trim_end_matches("add9")),
        // Down to the seventh of the minor chord there is.
        "7" if matches!(plain.as_str(), "m9" | "m11" | "m13") => "m7".to_owned(),
        "9" | "11" | "13" => match number {
            // The same again: the seventh it was over.
            Some(had) if had == pressed => now.replacen(had, "7", 1),
            Some(had) => now.replacen(had, pressed, 1),
            None if plain.starts_with("sus") => format!("{pressed}{now}"),
            None if plain.starts_with('6') || plain.starts_with("m6") => format!("{}{pressed}", plain.trim_end_matches('6')),
            None => format!("{now}{pressed}"),
        },
        alter if ALTERED.contains(&alter) => {
            if altered.contains(&alter) {
                now.replace(alter, "")
            } else if number.is_some() {
                format!("{now}{alter}")
            } else {
                format!("{now}7{alter}")
            }
        }
        "6" | "add9" if now.starts_with('m') && !now.starts_with("maj") => {
            if now == format!("m{pressed}") {
                "m".to_owned()
            } else {
                format!("m{pressed}")
            }
        }
        // The seventh of the triad there is.
        "7" if matches!(now, "m" | "dim") => format!("{now}7"),
        whole if whole == now => String::new(),
        whole => whole.to_owned(),
    }
}

/// Whether the key `pressed` is on in the quality `now`.
#[must_use]
pub fn is_on(now: &str, pressed: &str) -> bool {
    match pressed {
        "9" | "11" | "13" => quality(now, pressed) == now.replacen(pressed, "7", 1) && now.contains(pressed),
        "6" | "add9" => now.trim_start_matches('m') == pressed,
        alter if alter.starts_with(['b', '#']) => now.contains(alter),
        whole => now == whole,
    }
}

/// `symbol` (none: nothing there yet) with the root, or (`bass`) the bass,
/// made `root`. `None`: a bass with no chord to go under.
#[must_use]
pub fn rooted(symbol: Option<&str>, root: &str, bass: bool) -> Option<String> {
    match (symbol.and_then(chords::parts), bass) {
        (Some((marks, had, quality, _)), true) => Some(format!("{marks}{had}{quality}/{root}")),
        (None, true) => None,
        // Another root: a new chord, plain as pressed.
        (Some((marks, ..)), false) => Some(format!("{marks}{root}")),
        (None, false) => Some(root.to_owned()),
    }
}

/// `symbol`'s root, or its bass when it has one and `bass`, with `sign`
/// (`#`, `b`) put on, or taken off.
#[must_use]
pub fn signed(symbol: &str, sign: char, bass: bool) -> Option<String> {
    let turned = |root: &str| {
        let bare: String = root.chars().filter(|c| !matches!(c, '#' | 'b')).collect();
        let on = root.contains(sign);
        let degree = bare.starts_with(|c: char| c.is_ascii_digit());
        match (on, degree) {
            (true, _) => bare,
            (false, true) => format!("{sign}{bare}"),
            (false, false) => format!("{bare}{sign}"),
        }
    };
    let (marks, root, quality, under) = chords::parts(symbol)?;
    Some(match under.strip_prefix('/').filter(|_| bass) {
        Some(under) => format!("{marks}{root}{quality}/{}", turned(under)),
        None => format!("{marks}{}{quality}{under}", turned(root)),
    })
}

/// What takes the chord on `from` to `to` (each a bar and a beat): the two
/// change places when there's a chord there already; else what sounds where
/// it was is the chord before it, or nothing before the first.
#[must_use]
pub fn chord_moved(page: &ChartPage, from: (u32, u32), to: (u32, u32)) -> Vec<ChartAction> {
    let on = |(bar, beat): (u32, u32)| {
        let bar = page.bar(bar)?;
        let at = beat.checked_sub(1)? * bar.beat_ticks();
        bar.slots.iter().find(|slot| slot.at == at).and_then(|slot| match &slot.kind {
            SlotKind::Chord { symbol, pushed } => Some((symbol.clone(), *pushed)),
            _ => None,
        })
    };
    let Some(moved) = on(from).filter(|_| from != to) else {
        return Vec::new();
    };
    let put = |(bar, beat): (u32, u32), (chord, pushed): (String, Option<chart::Push>)| {
        let push = pushed.map(|by| ChartAction::SetPush {
            bar,
            beat,
            pushed: true,
            by,
        });
        [ChartAction::SetChord { bar, beat, chord }].into_iter().chain(push)
    };
    let there = on(to);
    let mut actions: Vec<ChartAction> = put(to, moved).collect();
    match there {
        Some(there) => actions.extend(put(from, there)),
        None => {
            let (bar, beat) = from;
            let bars = page.sections.iter().flat_map(|section| &section.bars);
            let before = bars
                .flat_map(|bar| {
                    bar.slots
                        .iter()
                        .map(move |slot| ((bar.number, slot.at / bar.beat_ticks().max(1) + 1), &slot.kind))
                })
                .take_while(|(at, _)| *at < from)
                .filter_map(|(at, kind)| match kind {
                    SlotKind::Chord { symbol, .. } => Some((at.0, symbol.clone())),
                    _ => None,
                })
                .last();
            actions.push(match before {
                Some((had, _)) if had == bar => ChartAction::CarryOver { bar, beat },
                Some((_, chord)) => ChartAction::SetChord { bar, beat, chord },
                None => ChartAction::SetRest { bar, beat },
            });
        }
    }
    actions
}

impl Keyflow {
    /// What the bar at the foot is for now; none: it isn't there.
    #[must_use]
    pub fn touch_pane(&self) -> Option<Pane> {
        if self.space() != SpaceId::Chart || (self.sheet)().is_some() || self.annotating().is_some() {
            return None;
        }
        (self.touch)().shown(self.phone(), &self.page.read())
    }

    /// How the page is held for what the bar is for: near enough for a line of
    /// the staff to be hit once a note is placed, until the notes are done.
    /// Chords, marks and words stand off the staff: for them, and as a chart
    /// opens, the whole line is across the view.
    #[must_use]
    pub fn touch_aim(&self, written: Option<Selected>) -> Aim {
        let (pane, typing) = (self.touch_pane(), self.page.read().typing.is_some());
        Aim {
            space: self.note_space().filter(|_| (self.touch)().placed),
            handles: pane.is_none() || (pane == Some(Pane::Select) && !typing),
            section: written,
            typed: self.text_entry(),
        }
    }

    /// How big a staff space is, at least, where notes are written with a
    /// finger; none while chords or rhythms are, on the whole line.
    fn note_space(&self) -> Option<f64> {
        let by_degree = self.page.read().input.by_degree;
        match self.touch_pane()? {
            Pane::Notes => Some(11.0),
            Pane::Duration if by_degree == Some(keyflow_lang::edit::Kind::Notes) => Some(8.0),
            _ => None,
        }
    }

    /// The chart was changed in the window: with the notes' keys up, that's a
    /// note placed.
    pub(crate) fn touch_placed(mut self) {
        if self.note_space().is_some() && !self.touch.peek().placed {
            self.touch.write().placed = true;
        }
    }

    /// The page touched by a finger where it was by mouse, or the other way.
    pub(crate) fn touch_began(mut self, before: bool, now: bool) {
        if before != now {
            self.touch.with_mut(|touch| touch.clears = now);
        }
    }

    /// `pane` chosen: in or out of note input with it.
    pub fn choose_pane(mut self, pane: Pane) {
        // Text just typed is the chart the next keys write in.
        self.flush_typed();
        let (mode, by_degree) = {
            let input = &self.page.peek().input;
            (input.mode, input.by_degree.is_some())
        };
        self.touch.with_mut(|touch| {
            *touch = Touch {
                pane: Some(pane),
                octave: false,
                turning: None,
                qualities: None,
                choices: None,
                bass: false,
                under: false,
                extends: false,
                rest: false,
                wrote: None,
                placed: false,
                ..*touch
            }
        });
        self.sheet.set(None);
        self.remember_lengths(pane == Pane::Duration);
        // Where the chart is gone on with, unless something is chosen.
        if pane == Pane::Chords
            && self.chord_at().is_none()
            && let Some((bar, beat)) = crate::chord_pad::begins(&self.last_page.peek())
        {
            self.select(Selected::Beat { bar, beat });
        }
        match pane {
            Pane::Duration => self.touch_lengths(),
            // A phone's text is the chart's own, all of it ([`crate::text_mode`]).
            Pane::Text if self.phone() && mode.is_input() => self.touch_does(ChartViewAction::LeaveChartInput),
            Pane::Text if self.phone() => {}
            Pane::Text if mode != Mode::Syntax => self.touch_does(ChartViewAction::NoteInputViaSyntax),
            Pane::Notes if mode != Mode::NoteName || by_degree => self.touch_does(ChartViewAction::NoteInputByName),
            Pane::Select | Pane::Chords | Pane::Marks if mode.is_input() => self.touch_does(ChartViewAction::LeaveChartInput),
            _ => {}
        }
    }

    /// Words typed: on what's selected, or going on where the chart has none
    /// yet when nothing is or notes were being put in.
    pub fn touch_words(self) {
        let entered = {
            let page = self.page.peek();
            page.input.mode.is_input().then(|| page.input.cursor.bar as u32 + 1)
        };
        if entered.is_some() {
            self.choose_pane(Pane::Select);
        }
        if entered.is_some() || self.chord_at().is_none() {
            let tune = tune(&self.chart.peek().text);
            // The bar, not its first beat: its first word goes on its first note.
            if let Some(bar) = words_begin(&self.last_page.peek(), &tune, entered) {
                self.select(Selected::Bar(bar));
            }
        }
        self.run(Action::Words);
    }

    /// Done editing: a phone's chart is alone again, a tablet's bar goes.
    pub fn touch_done(mut self) {
        self.flush_typed();
        if self.page.peek().input.mode.is_input() {
            self.touch_does(ChartViewAction::LeaveChartInput);
        }
        // The chart stays where it was worked on, and plays from there next.
        if *self.playhead.peek() < 0.0
            && let Some(from) = self.selected_from()
        {
            self.resume.set(from);
        }
        let Touch {
            piano,
            clears,
            pace,
            lengths,
            ..
        } = *self.touch.peek();
        self.touch.set(Touch {
            lengths,
            piano,
            clears,
            pace,
            ..Touch::default()
        });
        self.select(Selected::Nothing);
        self.bare.set(true);
    }

    /// `action` done by the page, as its key does it.
    pub fn touch_does(self, action: ChartViewAction) {
        let why = self.keys().run(action).err();
        let mut said = self.said;
        said.set(why);
    }

    /// Fingers that tapped the page together: two undo, three redo. A chart
    /// being read on a phone has nothing undone by them.
    pub fn touch_tapped(self, fingers: usize) {
        if self.phone() && self.touch.peek().pane.is_none() {
            return;
        }
        match fingers {
            2 => self.run(Action::Undo),
            3 => self.run(Action::Redo),
            _ => {}
        }
    }

    /// The beat the chord pad writes on: the one selected, or its bar's first.
    #[must_use]
    pub fn chord_at(&self) -> Option<(u32, u32)> {
        match self.page.read().selected {
            Selected::Beat { bar, beat } => Some((bar, beat)),
            Selected::Bar(bar) | Selected::Bars { from: bar, .. } => Some((bar, 1)),
            Selected::Nothing | Selected::Section(_) => None,
        }
    }

    /// The chord on one beat taken to another, as one step.
    ///
    /// # Errors
    ///
    /// Why it can't go there.
    pub fn move_chord(self, [from, to]: [(u32, u32); 2]) -> Result<(), String> {
        let actions = chord_moved(&self.last_page.peek(), from, to);
        self.chart_done(actions)
    }

    /// `actions` done to the chart as one step, or none of them.
    pub(crate) fn chart_done(self, actions: Vec<ChartAction>) -> Result<(), String> {
        if let Some(name) = (self.shown_for)().name() {
            return Err(format!("Shown for {name}: choose As written in Info to edit"));
        }
        let mut refused = None;
        self.change(|chart| refused = chart.apply_all(&actions).err().map(|why| why.to_string()));
        let mut said = self.said;
        said.set(refused.clone());
        refused.map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod tests {
    use chart::{PageBar, PageSection, Slot};

    use super::*;

    #[test]
    fn a_quality_pressed_replaces_another_and_again_takes_it_off() {
        let presses = |list: &[&str]| list.iter().fold(String::new(), |now, press| quality(&now, press));
        assert_eq!(presses(&["m"]), "m");
        assert_eq!(presses(&["m", "m"]), "");
        assert_eq!(presses(&["m", "7"]), "m7");
        assert_eq!(presses(&["dim", "7"]), "dim7");
        assert_eq!(presses(&["maj7", "9"]), "maj9");
        assert_eq!(presses(&["m7", "11", "11"]), "m7");
        assert_eq!(presses(&["7", "b9"]), "7b9");
        assert_eq!(presses(&["#11"]), "7#11");
        assert_eq!(presses(&["7", "b9", "b9"]), "7");
        assert_eq!(presses(&["7", "b9", "13"]), "13b9");
        assert_eq!(presses(&["sus4", "9"]), "9sus4");
        assert_eq!(
            [presses(&["add9", "9"]), presses(&["m", "add9", "11"])],
            ["9", "m11"].map(str::to_owned)
        );
        assert_eq!([presses(&["m7", "9", "7"]), presses(&["9", "7"])], ["m7", "7"].map(str::to_owned));
        assert_eq!([presses(&["m", "6"]), presses(&["m", "6", "6"])], ["m6", "m"].map(str::to_owned));
        let on = |now: &str| {
            crate::chord_pad::MORE
                .iter()
                .chain([&("add9", "add9")])
                .filter(|key| key.0 != "sus2")
                .map(|key| key.0)
                .filter(|key| is_on(now, key))
                .collect::<Vec<_>>()
        };
        assert_eq!(on("m9"), ["9"]);
        assert_eq!(on("7b9"), ["b9"]);
        assert_eq!(on("13b9"), ["13", "b9"]);
        assert_eq!(on("m6"), ["6"]);
        assert_eq!(on("add9"), ["add9"]);
    }

    #[test]
    fn every_chord_the_pad_makes_is_one_the_chart_reads() {
        let all = || {
            crate::chord_pad::QUALITIES
                .iter()
                .chain(&crate::chord_pad::MORE)
                .map(|q| q.0)
                .chain([""])
        };
        for whole in all() {
            for over in all() {
                // As pressed: each over nothing, then over that.
                let first = if whole.is_empty() { String::new() } else { quality("", whole) };
                let made = if over.is_empty() { first } else { quality(&first, over) };
                let chord = format!("Bb{made}/D");
                let written = chart_editing::edit_text(
                    "S\n120bpm 4/4 #Bb\n\nVS 2\nBb | F\n",
                    &ChartAction::SetChord {
                        bar: 1,
                        beat: 1,
                        chord: chord.clone(),
                    },
                );
                let text = written.unwrap_or_else(|why| panic!("{whole:?} then {over:?} made {chord}: {why}"));
                assert!(text.contains(&chord), "{text}");
                keyflow_lang::text::chart::read_document(&text).unwrap_or_else(|why| panic!("{chord}: {why}"));
            }
        }
    }

    #[test]
    fn a_degree_pressed_flat_or_sharp_by_touch_is_written() {
        for (degree, sign) in [("7", 'b'), ("4", '#')] {
            let chord = signed(degree, sign, false).expect("signs it");
            let action = ChartAction::SetChord {
                bar: 1,
                beat: 1,
                chord: chord.clone(),
            };
            let text = chart_editing::edit_text("S\n120bpm 4/4 #Bb\n\nVS 2\n1 | 5\n", &action).expect("written");
            assert!(text.contains(&format!("{chord} | 5")), "{text}");
        }
    }

    #[test]
    fn a_root_a_sign_and_a_bass_are_pressed_onto_a_symbol() {
        assert_eq!(rooted(None, "G", false).as_deref(), Some("G"));
        assert_eq!(rooted(Some("Am7/G"), "D", false).as_deref(), Some("D"));
        assert_eq!(rooted(Some("Am7"), "G", true).as_deref(), Some("Am7/G"));
        assert_eq!(rooted(None, "G", true), None);
        assert_eq!(signed("Fm7", '#', false).as_deref(), Some("F#m7"));
        assert_eq!(signed("F#m7", '#', false).as_deref(), Some("Fm7"));
        assert_eq!(signed("F#m7", 'b', false).as_deref(), Some("Fbm7"));
        assert_eq!(signed("D/F", '#', true).as_deref(), Some("D/F#"));
        assert_eq!(signed("7", 'b', false).as_deref(), Some("b7"));
    }

    fn page() -> ChartPage {
        let beat = chart::TICKS_PER_WHOLE / 4;
        let chord = |at: u32, symbol: &str| Slot {
            at: at * beat,
            length: beat,
            kind: SlotKind::Chord {
                symbol: symbol.into(),
                pushed: None,
            },
        };
        let bar = |number, slots| PageBar {
            number,
            meter: (4, 4),
            slots,
            ..PageBar::default()
        };
        ChartPage {
            sections: vec![PageSection {
                name: "Verse".into(),
                bars: vec![bar(1, vec![chord(0, "G"), chord(2, "D")]), bar(2, vec![chord(0, "Em")])],
            }],
            ..ChartPage::default()
        }
    }

    #[test]
    fn a_chord_moved_leaves_the_one_before_it_sounding() {
        let set = |bar, beat, chord: &str| ChartAction::SetChord {
            bar,
            beat,
            chord: chord.into(),
        };
        assert_eq!(
            chord_moved(&page(), (1, 3), (1, 4)),
            [set(1, 4, "D"), ChartAction::CarryOver { bar: 1, beat: 3 }]
        );
        assert_eq!(chord_moved(&page(), (2, 1), (2, 3)), [set(2, 3, "Em"), set(2, 1, "D")]);
        assert_eq!(
            chord_moved(&page(), (1, 1), (1, 2)),
            [set(1, 2, "G"), ChartAction::SetRest { bar: 1, beat: 1 }]
        );
        assert_eq!(
            chord_moved(&page(), (1, 3), (2, 1)),
            [set(2, 1, "D"), set(1, 3, "Em")],
            "they change places"
        );
        assert!(chord_moved(&page(), (1, 2), (2, 1)).is_empty(), "no chord there to move");
    }

    #[test]
    fn a_phone_has_the_bar_while_editing_and_a_tablet_when_a_finger_selects() {
        let (reading, editing) = (
            Touch::default(),
            Touch {
                pane: Some(Pane::Select),
                ..Touch::default()
            },
        );
        let picked = PageState {
            touched: true,
            selected: Selected::Bar(2),
            ..PageState::default()
        };
        assert_eq!(reading.shown(true, &picked), None);
        assert_eq!(editing.shown(true, &picked), Some(Pane::Select));
        let marking = Touch {
            pane: Some(Pane::Marks),
            ..Touch::default()
        };
        assert_eq!(marking.shown(true, &picked), Some(Pane::Marks));
        assert_eq!(reading.shown(false, &picked), Some(Pane::Select));
        assert_eq!(
            reading.shown(false, &PageState { touched: false, ..picked }),
            None,
            "by mouse the toolbar does"
        );
    }

    #[test]
    fn words_go_on_at_the_tune_just_entered() {
        // An intro of chords, four bars of tune with words on the first, an empty bar.
        let bar = |number, sung: bool| PageBar {
            number,
            lyric: sung.then(|| "Hold".to_owned()),
            ..PageBar::default()
        };
        let page = ChartPage {
            sections: vec![PageSection {
                name: "Verse".into(),
                bars: (1..=6).map(|n| bar(n, n == 2)).collect(),
            }],
            ..ChartPage::default()
        };
        let tune = [false, true, true, true, true, false];
        assert_eq!(words_begin(&page, &tune, Some(5)), Some(3), "from where its words end");
        assert_eq!(words_begin(&page, &tune, Some(6)), Some(3), "the cursor in the bar after it");
        assert_eq!(words_begin(&page, &tune, None), Some(3), "not the intro");
        assert_eq!(words_begin(&page, &[false; 6], None), Some(1), "no tune: a bar without words");
        assert_eq!(words_begin(&ChartPage::default(), &[], None), None);
    }
}
