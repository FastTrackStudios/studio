//! Everything a person or an agent can do in Keyflow's window, as one
//! list: each action has a name (`keyflow do <name>`), what its button
//! says, and its key. The toolbar's and the palette's buttons send these;
//! the `?` sheet lists them.
//!
//! What each one does is one of three: a chart view action (the engraved
//! page's note input, the same as its keys), a change to the window's
//! slots, or one of Keyflow's own (a space, the `?` sheet, the transport).

use app_frame::slots::{Slot, SlotAction};
use chart::{Articulation, BarMark, Barline, ChartViewAction, Feel, Gradual, Navigation, NoteMark, Push, Starts, Swell};
use keyflow_lang::edit::Value;

use crate::parts;

/// The clef at `place` in [`chart::CLEFS`].
#[must_use]
pub fn clef_word(place: u8) -> &'static str {
    chart::CLEFS[usize::from(place).min(chart::CLEFS.len() - 1)]
}

/// How notes are entered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputMode {
    /// Keyflow's text typed at the cursor.
    Text,
    /// A duration, then a letter (MuseScore's note input).
    Note,
    /// The pitch, then the duration.
    Duration,
    /// Duration mode: a length chosen, then the key's degrees ([`crate::length_pad`]).
    Degrees,
}

impl InputMode {
    pub const ALL: [InputMode; 4] = [InputMode::Text, InputMode::Note, InputMode::Duration, InputMode::Degrees];
    /// The ones with a button; the pitch first is on its key alone.
    pub const SHOWN: [InputMode; 3] = [InputMode::Text, InputMode::Note, InputMode::Degrees];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            InputMode::Text => "Text",
            InputMode::Note => "Note",
            InputMode::Duration => "Pitch first",
            InputMode::Degrees => "Duration",
        }
    }

    /// The note input mode it is.
    #[must_use]
    pub fn mode(self) -> keyflow_lang::edit::Mode {
        match self {
            InputMode::Text => keyflow_lang::edit::Mode::Syntax,
            InputMode::Note | InputMode::Degrees => keyflow_lang::edit::Mode::NoteName,
            InputMode::Duration => keyflow_lang::edit::Mode::Duration,
        }
    }
}

/// The note values the toolbar offers, longest first.
pub const NOTE_VALUES: [Value; 6] = [
    Value::Whole,
    Value::Half,
    Value::Quarter,
    Value::Eighth,
    Value::Sixteenth,
    Value::ThirtySecond,
];

/// What a note value is called, and the digit that picks it (MuseScore's:
/// 7 a whole, 5 a quarter, 2 a 32nd).
#[must_use]
pub fn value_name(value: Value) -> (&'static str, u8) {
    match value {
        Value::Whole => ("Whole", 7),
        Value::Half => ("Half", 6),
        Value::Quarter => ("Quarter", 5),
        Value::Eighth => ("Eighth", 4),
        Value::Sixteenth => ("16th", 3),
        Value::ThirtySecond => ("32nd", 2),
        Value::SixtyFourth => ("64th", 1),
    }
}

/// A Keyflow action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    /// Go to Home or the chart.
    Space(SpaceId),
    /// Into an input mode (again: back to Normal).
    Input(InputMode),
    /// Out of input; nothing selected.
    Leave,
    /// The next note's value.
    Note(Value),
    Dot,
    Tie,
    /// A slur over the notes selected.
    Slur,
    /// One beam over the notes selected, or a note by itself.
    Beam,
    Tenuto,
    /// A drum note's X head, parentheses, tremolo, flam or drag, or left to
    /// ring; a staccatissimo, a fall.
    NoteMark(NoteMark),
    /// A grace note a step below.
    GraceNote,
    Rest,
    /// A space on chord symbols (`s4`): silent, not drawn.
    SilentSpace,
    /// This many notes in the time of one.
    Tuplet(u8),
    /// The next note flat (-1), natural (0) or sharp (1).
    Accidental(i8),
    /// The key's chord on degree 1 to 7, written on the selected beat.
    Degree(u8),
    /// The chord on the selected beat pushed that much early, or pulled late, or back.
    Push(Push),
    /// A chord symbol typed on the selected beat.
    TypeChord,
    /// A key change typed from the selected bar.
    KeyChange,
    /// Words typed for the selected bar.
    Words,
    /// A cue typed for the selected bar: words for the band, or an
    /// instrument's (`@drums Fill`).
    Cue,
    /// A dynamic typed on the beat, the bar or the notes selected.
    Dynamic,
    /// The selected beat's chord accented, or short, or not.
    Articulate(Articulation),
    /// A new section of this kind after the selected one (at the end with
    /// none selected), of the palette's bar count, selected to be named.
    AddSection(SectionKind),
    /// The whole chart a semitone up (1) or down (-1): its keys, chords and
    /// written notes together.
    Transpose(i8),
    /// The whole chart, or the bars selected, to a key asked for.
    TransposeTo,
    /// The selected bars kept to be pasted.
    CopyBars,
    /// The selected bars' chords kept without their melodies: pasted, they
    /// leave the melodies there alone.
    CopyChords,
    /// How the selected chord is held typed, for its fretboard diagram.
    Frets,
    /// The notes selected kept, and rests in their place; bars selected
    /// kept and taken out.
    CutNotes,
    /// The bars kept written from the selected bar on.
    PasteBars,
    /// The bars kept put in as new bars before the selection.
    PasteAsNewBars,
    /// In note input the last note again; else the selected bars written
    /// again after themselves.
    Repeat,
    /// The selected bars written as one long rest (`R1*4`): a
    /// multi-measure rest, one thick bar with the count over it.
    LongRest,
    /// A bar added after the selected one.
    AddBar,
    /// A bar added before the selected one.
    AddBarBefore,
    /// The selected bars out.
    RemoveBar,
    /// The chart opened with a pickup this long, a bar that isn't counted
    /// (`Pickup(1, 4)` is a quarter); of 0, the one there out.
    Pickup(u8, u8),
    /// The selected section's name typed.
    RenameSection,
    /// The selected section again, linked to it (a chorus again): the song
    /// grows by it, its audio moved on whole.
    SectionAgain,
    /// The selected section's occurrence taken out; the song closes up.
    RemoveSection,
    /// The selected section moved one earlier, its audio with it.
    SectionEarlier,
    /// The selected section moved one later.
    SectionLater,
    /// The selected section made a copy of its own.
    UnlinkSection,
    /// The selected section in the clef of this place in [`chart::CLEFS`].
    Clef(u8),
    /// A mark put on the selected bar, or taken off it when it's there.
    Mark(Mark),
    /// The mix a step toward the piano (+1) or the reference (-1).
    Mix(i8),
    /// Practised five percent faster (+1) or slower (-1), at its own pitch.
    Speed(i8),
    /// The selected bars (none: the section playing) played round and
    /// round; again, on to the end.
    Loop,
    /// A click on every beat while it plays, on or off.
    Click,
    /// The chords alone played, the melody alone, or both again.
    Plays,
    /// The pen out over the chart, or put away: the person's own marks.
    Annotate,
    /// The selected bars kept as a snippet.
    SaveSnippet,
    /// The library's snippet `n` (from 1) written from the selected bar.
    InsertSnippet(u8),
    /// A new chart in the library, opened: a title, a key, a tempo and a
    /// meter, and one section of empty bars to write in.
    NewChart,
    /// The open chart's title, artist, key, meter, tempo, clef and pickup.
    ChartSetup,
    /// The chart printed as this window shows it, or kept as a PDF by the
    /// print dialog ([`crate::handout`]).
    Print,
    /// Printed as [`Action::Print`] does, a part for each instrument after
    /// the chart as written.
    PrintParts,
    /// The chart saved as a `.kf` file.
    SaveFile,
    /// The chart saved as a file for other programs.
    SaveAs(keyflow_export::Format),
    /// The chart as this player reads it, in this window.
    ShowFor(crate::shown::ShownFor),
    /// The lyrics on this window's page, or left out.
    ShowLyrics,
    /// The cues on this window's page, or left out.
    ShowCues,
    /// The open chart kept again as a chart of its own, once it has a name.
    CopyChart,
    /// The chart shown closed: its tab goes, its file stays.
    CloseTab,
    /// The chart in the next tab, round the end.
    NextTab,
    /// The chart in the tab before.
    PreviousTab,
    /// The set's next song: its project opened, in place of the one shown.
    NextSong,
    /// The set's song before.
    PreviousSong,
    /// Our last step taken back (each person's own: someone else's edits stay).
    Undo,
    /// The last step taken back done again.
    Redo,
    /// The palette shown or hidden.
    Palette,
    /// The right panel showing the text, or hidden.
    TextPanel,
    /// The right panel showing the inspector, or hidden.
    Inspector,
    /// The sheet over the chart closed (a phone's palette, Text or Inspector).
    CloseSheet,
    /// A phone's chart alone (its progress over it, the transport under it),
    /// or with the window's bars round it.
    ChartOnly,
    /// The Text panel's hints (`VS` → `Verse 1a`, `5` → `G`) shown or
    /// hidden; hidden at first.
    Hints,
    /// A bar or a section typed, and gone to.
    GoTo,
    /// Notes and chords heard as they are entered, changed or pressed, or not;
    /// heard at first.
    HearNotes,
    /// The `?` sheet of every action and its key.
    Help,
    Play,
    Stop,
    /// To where the section playing began, or the one before it.
    PreviousSection,
    /// To the next section.
    NextSection,
}

/// The sections the palette adds, by what a person calls them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SectionKind {
    Intro,
    Verse,
    PreChorus,
    Chorus,
    Bridge,
    Instrumental,
    Solo,
    Outro,
    /// One of the chart's own, named after (Break, Tag, End).
    Other,
}

impl SectionKind {
    pub const ALL: [SectionKind; 9] = [
        SectionKind::Intro,
        SectionKind::Verse,
        SectionKind::PreChorus,
        SectionKind::Chorus,
        SectionKind::Bridge,
        SectionKind::Instrumental,
        SectionKind::Solo,
        SectionKind::Outro,
        SectionKind::Other,
    ];

    /// What it's called (and what the chart writes it as).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            SectionKind::Intro => "Intro",
            SectionKind::Verse => "Verse",
            SectionKind::PreChorus => "Pre-Chorus",
            SectionKind::Chorus => "Chorus",
            SectionKind::Bridge => "Bridge",
            SectionKind::Instrumental => "Instrumental",
            SectionKind::Solo => "Solo",
            SectionKind::Outro => "Outro",
            SectionKind::Other => "Section",
        }
    }

    /// Its cell's face (the chart's own word for it).
    #[must_use]
    pub fn face(self) -> &'static str {
        match self {
            SectionKind::Intro => "IN",
            SectionKind::Verse => "VS",
            SectionKind::PreChorus => "PRE",
            SectionKind::Chorus => "CH",
            SectionKind::Bridge => "BR",
            SectionKind::Instrumental => "INST",
            SectionKind::Solo => "SOLO",
            SectionKind::Outro => "OUT",
            SectionKind::Other => "Other…",
        }
    }
}

/// A mark the palette puts on the selected bar (a range: a repeat around
/// it). Pressed again on a bar that has it, it comes off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mark {
    /// A dynamic, by its place in [`chart::DYNAMICS`].
    Dynamic(u8),
    /// A tempo change, at the palette's tempo.
    Tempo,
    /// The meter from the bar on.
    Meter(u8, u8),
    /// The meter of this bar only, the one before it back after.
    OneBar(u8, u8),
    /// The bar before it again, drawn as the sign for it.
    RepeatBar,
    /// As many bars before it again, under one sign: 2 or 4.
    RepeatBars(u8),
    RepeatStart,
    /// A repeat's end, played this many times in all.
    RepeatEnd(u8),
    Ending(u8),
    Sign(Navigation),
    /// Swing, or even eighths, from the bar on.
    Feel(Feel),
    /// The bar starts a line, or a page.
    Break(Starts),
    /// The line a bar is closed with.
    Barline(Barline),
    /// Louder or softer little by little over the selected bars.
    Hairpin(Swell),
    /// Slower or faster little by little over the selected bars.
    Gradual(Gradual),
    /// Back to the tempo before it.
    ATempo,
}

/// The meters the palette offers, MuseScore's and the odd ones bands play.
pub const METERS: [(u8, u8); 16] = [
    (2, 4),
    (3, 4),
    (4, 4),
    (5, 4),
    (6, 4),
    (7, 4),
    (2, 2),
    (3, 2),
    (3, 8),
    (5, 8),
    (6, 8),
    (7, 8),
    (9, 8),
    (10, 8),
    (11, 8),
    (12, 8),
];

/// The most times a repeat is played ([`chart::check_mark`]).
const MOST_TIMES: u8 = 9;

impl Mark {
    /// Every mark, in the palette's order.
    #[must_use]
    pub fn all() -> Vec<Mark> {
        let mut all: Vec<Mark> = (0..chart::DYNAMICS.len()).map(|n| Mark::Dynamic(n as u8)).collect();
        all.push(Mark::Tempo);
        all.extend(METERS.map(|(n, d)| Mark::Meter(n, d)));
        all.extend(METERS.map(|(n, d)| Mark::OneBar(n, d)));
        all.extend([Mark::RepeatBar, Mark::RepeatBars(2), Mark::RepeatBars(4), Mark::RepeatStart]);
        all.extend((2..=MOST_TIMES).map(Mark::RepeatEnd));
        all.extend([1, 2, 3].map(Mark::Ending));
        all.extend(Navigation::ALL.map(Mark::Sign));
        all.extend(Barline::ALL.map(Mark::Barline));
        all.extend(Feel::ALL.map(Mark::Feel));
        all.extend([Starts::Line, Starts::Page].map(Mark::Break));
        all.extend([Swell::Crescendo, Swell::Diminuendo].map(Mark::Hairpin));
        all.extend(Gradual::ALL.map(Mark::Gradual));
        all.push(Mark::ATempo);
        all
    }

    fn dynamic(n: u8) -> &'static str {
        chart::DYNAMICS.get(usize::from(n)).copied().unwrap_or("mf")
    }

    /// Its name after `mark.` (`dynamic.mf`, `meter.6-8`, `sign.ds-al-coda`).
    #[must_use]
    pub fn id(self) -> String {
        match self {
            Mark::Dynamic(n) => format!("dynamic.{}", Mark::dynamic(n)),
            Mark::Tempo => "tempo".into(),
            Mark::Meter(n, d) => format!("meter.{n}-{d}"),
            Mark::OneBar(n, d) => format!("one-bar.{n}-{d}"),
            Mark::RepeatBar => "repeat.bar".into(),
            Mark::RepeatBars(bars) => format!("repeat.{bars}-bars"),
            Mark::RepeatStart => "repeat.start".into(),
            Mark::RepeatEnd(2) => "repeat.end".into(),
            Mark::RepeatEnd(times) => format!("repeat.end-{times}"),
            Mark::Ending(n) => format!("ending.{n}"),
            Mark::Sign(sign) => format!("sign.{}", sign.words().to_lowercase().replace('.', "").replace(' ', "-")),
            Mark::Barline(Barline::Double) => "barline.double".into(),
            Mark::Barline(Barline::Final) => "barline.final".into(),
            Mark::Barline(Barline::Dashed) => "barline.dashed".into(),
            Mark::Feel(feel) => format!("feel.{}", feel.words().to_lowercase()),
            Mark::Break(Starts::Line) => "break.line".into(),
            Mark::Break(Starts::Page) => "break.page".into(),
            Mark::Hairpin(Swell::Crescendo) => "hairpin.crescendo".into(),
            Mark::Hairpin(Swell::Diminuendo) => "hairpin.diminuendo".into(),
            Mark::Gradual(change) => format!("tempo.{}", change.word()),
            Mark::ATempo => "tempo.a-tempo".into(),
        }
    }

    /// What the `?` sheet and its tooltip call it.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Mark::Dynamic(n) => format!("Dynamic {}", Mark::dynamic(n)),
            Mark::Tempo => "Tempo change".into(),
            Mark::Meter(n, d) => format!("Meter {n}/{d}"),
            Mark::OneBar(n, d) => format!("Meter {n}/{d}, this bar only"),
            Mark::RepeatBar => "Repeat the bar before".into(),
            Mark::RepeatBars(bars) => format!("Repeat the {bars} bars before, under one sign"),
            Mark::RepeatStart => "Start repeat".into(),
            Mark::RepeatEnd(2) => "End repeat".into(),
            Mark::RepeatEnd(times) => format!("End repeat, played {times} times"),
            Mark::Ending(n) => format!("Ending {n}"),
            Mark::Sign(sign) => sign.words().into(),
            Mark::Barline(Barline::Double) => "Double barline after this bar".into(),
            Mark::Barline(Barline::Final) => "Final barline after this bar".into(),
            Mark::Barline(Barline::Dashed) => "Dashed barline after this bar".into(),
            Mark::Feel(feel) => format!("{} from here", feel.words()),
            Mark::Break(Starts::Line) => "Start a line here".into(),
            Mark::Break(Starts::Page) => "Start a page here".into(),
            Mark::Hairpin(Swell::Crescendo) => "Crescendo over what is selected".into(),
            Mark::Hairpin(Swell::Diminuendo) => "Diminuendo over what is selected".into(),
            Mark::Gradual(Gradual::Rit) => "Ritardando over what is selected".into(),
            Mark::Gradual(Gradual::Rall) => "Rallentando over what is selected".into(),
            Mark::Gradual(Gradual::Accel) => "Accelerando over what is selected".into(),
            Mark::ATempo => "Back to the tempo before".into(),
        }
    }

    /// What its cell shows.
    #[must_use]
    pub fn face(self, tempo: u32) -> String {
        match self {
            Mark::Dynamic(n) => Mark::dynamic(n).into(),
            Mark::Tempo => format!("♩ = {tempo}"),
            Mark::Meter(n, d) | Mark::OneBar(n, d) => format!("{n}/{d}"),
            Mark::RepeatBar => "%".into(),
            Mark::RepeatBars(bars) => format!("% {bars}"),
            Mark::RepeatStart => "|:".into(),
            Mark::RepeatEnd(2) => ":|".into(),
            Mark::RepeatEnd(times) => format!(":| ×{times}"),
            Mark::Ending(n) => format!("{n}."),
            Mark::Sign(sign) => sign.words().into(),
            Mark::Barline(Barline::Double) => "‖".into(),
            Mark::Barline(Barline::Final) => "𝄂".into(),
            Mark::Barline(Barline::Dashed) => "┆".into(),
            Mark::Feel(feel) => feel.words().into(),
            Mark::Break(Starts::Line) => "New line".into(),
            Mark::Break(Starts::Page) => "New page".into(),
            Mark::Hairpin(Swell::Crescendo) => "cresc.".into(),
            Mark::Hairpin(Swell::Diminuendo) => "dim.".into(),
            Mark::Gradual(change) => format!("{}.", change.word()),
            Mark::ATempo => "a tempo".into(),
        }
    }

    /// The chart's mark it writes, a tempo at `tempo`, a dynamic on beat 1,
    /// a hairpin over a bar.
    #[must_use]
    pub fn bar_mark(self, tempo: u32) -> BarMark {
        match self {
            Mark::Dynamic(n) => BarMark::Dynamic {
                level: Mark::dynamic(n).into(),
                beat: 1,
            },
            Mark::Tempo => BarMark::Tempo { bpm: tempo },
            Mark::Meter(numerator, denominator) => BarMark::Meter {
                numerator,
                denominator,
                once: false,
            },
            Mark::OneBar(numerator, denominator) => BarMark::Meter {
                numerator,
                denominator,
                once: true,
            },
            Mark::RepeatBar => BarMark::RepeatBar,
            Mark::RepeatBars(bars) => BarMark::RepeatBars { bars },
            Mark::RepeatStart => BarMark::RepeatStart,
            Mark::RepeatEnd(times) => BarMark::RepeatEnd { times },
            Mark::Ending(number) => BarMark::Ending { number },
            Mark::Sign(sign) => BarMark::Navigation { sign },
            Mark::Barline(line) => BarMark::Barline { line },
            Mark::Feel(feel) => BarMark::Feel { feel },
            Mark::Break(starts) => BarMark::Break { starts },
            Mark::Hairpin(swell) => BarMark::Hairpin {
                swell,
                bars: 1,
                beat: 1,
                until: 0,
            },
            Mark::Gradual(change) => BarMark::Gradual {
                change,
                bars: 1,
                beat: 1,
                until: 0,
                to: None,
            },
            Mark::ATempo => BarMark::ATempo { beat: 1 },
        }
    }

    /// Whether a bar with `marks` has this one (a tempo: any tempo; a
    /// dynamic: on any beat; a hairpin: over any bars).
    #[must_use]
    pub fn on(self, marks: &[BarMark]) -> bool {
        marks.iter().any(|had| match (self, had) {
            (Mark::Tempo, BarMark::Tempo { .. }) => true,
            (Mark::Dynamic(n), BarMark::Dynamic { level, .. }) => Mark::dynamic(n) == level,
            (Mark::Hairpin(swell), BarMark::Hairpin { swell: had, .. }) => swell == *had,
            (Mark::Gradual(change), BarMark::Gradual { change: had, .. }) => change == *had,
            (Mark::ATempo, BarMark::ATempo { .. }) => true,
            (mark, had) => mark.bar_mark(0) == *had,
        })
    }
}

/// The pickups a palette offers, and none.
pub const PICKUPS: [(u8, u8); 6] = [(1, 8), (1, 4), (3, 8), (2, 4), (3, 4), (0, 4)];

/// Keyflow's spaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpaceId {
    Home,
    /// The setlists, Studio's own pages ([`crate::setlists`]).
    Setlists,
    Chart,
}

impl SpaceId {
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            SpaceId::Home => "home",
            SpaceId::Setlists => "setlists",
            SpaceId::Chart => "chart",
        }
    }
}

/// What an action does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Does {
    /// The engraved page's own action.
    Page(ChartViewAction),
    /// A change to the window's slots.
    Slots(SlotAction),
    /// Keyflow's own.
    Own,
}

/// What a tuplet of `notes` (2 to 9) is called.
fn tuplet_name(notes: u8) -> &'static str {
    [
        "Duplet",
        "Triplet",
        "Quadruplet",
        "Quintuplet",
        "Sextuplet",
        "Septuplet",
        "Octuplet",
        "Nonuplet",
    ][usize::from(notes.clamp(2, 9)) - 2]
}

impl Action {
    /// Every action, in the `?` sheet's order.
    #[must_use]
    pub fn all() -> Vec<Action> {
        let mut all = vec![
            Action::Space(SpaceId::Home),
            Action::Space(SpaceId::Setlists),
            Action::Space(SpaceId::Chart),
        ];
        all.extend(InputMode::ALL.map(Action::Input));
        all.push(Action::Leave);
        all.extend(NOTE_VALUES.map(Action::Note));
        all.extend([
            Action::Dot,
            Action::Tie,
            Action::Slur,
            Action::Beam,
            Action::Rest,
            Action::SilentSpace,
        ]);
        all.extend((2..=9).map(Action::Tuplet));
        all.extend([-1, 0, 1].map(Action::Accidental));
        all.extend((1..=7).map(Action::Degree));
        all.extend(PICKUPS.map(|(over, under)| Action::Pickup(over, under)));
        all.extend([
            Action::Push(Push::Eighth),
            Action::Push(Push::Sixteenth),
            Action::Push(Push::LateEighth),
            Action::Push(Push::LateSixteenth),
            Action::TypeChord,
            Action::KeyChange,
            Action::Words,
            Action::Cue,
            Action::Frets,
            Action::Dynamic,
            Action::Articulate(Articulation::Accent),
            Action::Articulate(Articulation::Staccato),
            Action::Articulate(Articulation::Marcato),
            Action::Tenuto,
            Action::Articulate(Articulation::Fermata),
            Action::Articulate(Articulation::Stop),
            Action::NoteMark(NoteMark::Cross),
            Action::NoteMark(NoteMark::Ghost),
            Action::NoteMark(NoteMark::Tremolo),
            Action::NoteMark(NoteMark::Staccatissimo),
            Action::NoteMark(NoteMark::Fall),
            Action::NoteMark(NoteMark::Flam),
            Action::NoteMark(NoteMark::Drag),
            Action::NoteMark(NoteMark::LetRing),
            Action::GraceNote,
            Action::AddBar,
            Action::AddBarBefore,
            Action::RemoveBar,
            Action::RenameSection,
            Action::SectionAgain,
            Action::RemoveSection,
            Action::SectionEarlier,
            Action::SectionLater,
            Action::UnlinkSection,
        ]);
        all.extend(SectionKind::ALL.map(Action::AddSection));
        all.extend((0_u8..).take(chart::CLEFS.len()).map(Action::Clef));
        all.extend([
            Action::Transpose(1),
            Action::Transpose(-1),
            Action::TransposeTo,
            Action::CopyBars,
            Action::CopyChords,
            Action::CutNotes,
            Action::PasteBars,
            Action::PasteAsNewBars,
            Action::Repeat,
            Action::LongRest,
        ]);
        all.extend(Mark::all().into_iter().map(Action::Mark));
        all.extend([
            Action::Mix(1),
            Action::Mix(-1),
            Action::Speed(1),
            Action::Speed(-1),
            Action::Loop,
            Action::Click,
            Action::Plays,
            Action::Annotate,
        ]);
        all.extend(crate::shown::ShownFor::all().map(Action::ShowFor));
        all.extend([Action::ShowLyrics, Action::ShowCues]);
        all.push(Action::SaveSnippet);
        all.extend((1..=9).map(Action::InsertSnippet));
        all.extend([
            Action::NewChart,
            Action::ChartSetup,
            Action::Print,
            Action::PrintParts,
            Action::SaveFile,
            Action::SaveAs(keyflow_export::Format::MusicXml),
            Action::SaveAs(keyflow_export::Format::Midi),
            Action::CopyChart,
            Action::CloseTab,
            Action::NextTab,
            Action::PreviousTab,
            Action::NextSong,
            Action::PreviousSong,
            Action::Undo,
            Action::Redo,
            Action::Palette,
            Action::TextPanel,
            Action::Inspector,
            Action::CloseSheet,
            Action::ChartOnly,
            Action::Hints,
            Action::GoTo,
            Action::HearNotes,
            Action::Help,
            Action::Play,
            Action::Stop,
            Action::PreviousSection,
            Action::NextSection,
        ]);
        all
    }

    /// Its name: what `keyflow do` and the MCP call it by.
    #[must_use]
    pub fn id(self) -> String {
        match self {
            Action::Space(space) => format!("space.{}", space.id()),
            Action::Input(InputMode::Duration) => "input.duration".into(),
            Action::Input(InputMode::Degrees) => "input.degrees".into(),
            Action::Input(mode) => format!("input.{}", mode.name().to_lowercase()),
            Action::Leave => "input.leave".into(),
            Action::Note(value) => format!("note.{}", value_name(value).0.to_lowercase()),
            Action::Dot => "note.dot".into(),
            Action::Tie => "note.tie".into(),
            Action::Slur => "note.slur".into(),
            Action::Beam => "note.beam".into(),
            Action::Tenuto => "note.tenuto".into(),
            Action::NoteMark(NoteMark::Cross) => "note.cross".into(),
            Action::NoteMark(NoteMark::Ghost) => "note.ghost".into(),
            Action::NoteMark(NoteMark::Tremolo) => "note.tremolo".into(),
            Action::NoteMark(NoteMark::Staccatissimo) => "note.staccatissimo".into(),
            Action::NoteMark(NoteMark::Fall) => "note.fall".into(),
            Action::NoteMark(NoteMark::Flam) => "note.flam".into(),
            Action::NoteMark(NoteMark::Drag) => "note.drag".into(),
            Action::NoteMark(NoteMark::LetRing) => "note.let-ring".into(),
            Action::GraceNote => "note.grace".into(),
            Action::Rest => "note.rest".into(),
            Action::SilentSpace => "note.space".into(),
            Action::Tuplet(notes) => format!("note.{}", tuplet_name(notes).to_lowercase()),
            Action::Accidental(-1) => "note.flat".into(),
            Action::Accidental(0) => "note.natural".into(),
            Action::Accidental(_) => "note.sharp".into(),
            Action::Degree(n) => format!("chord.degree-{n}"),
            Action::Push(Push::Eighth) => "chord.push".into(),
            Action::Push(Push::Sixteenth) => "chord.push-sixteenth".into(),
            Action::Push(Push::LateEighth) => "chord.pull".into(),
            Action::Push(Push::LateSixteenth) => "chord.pull-sixteenth".into(),
            Action::TypeChord => "chord.type".into(),
            Action::KeyChange => "chart.key-change".into(),
            Action::Words => "chart.words".into(),
            Action::Cue => "chart.cue".into(),
            Action::Frets => "chord.frets".into(),
            Action::Dynamic => "chart.dynamic".into(),
            Action::Articulate(Articulation::Accent) => "chord.accent".into(),
            Action::Articulate(Articulation::Staccato) => "chord.staccato".into(),
            Action::Articulate(Articulation::Marcato) => "chord.marcato".into(),
            Action::Articulate(Articulation::Fermata) => "chord.fermata".into(),
            Action::Articulate(Articulation::Stop) => "chord.stop".into(),
            Action::AddSection(kind) => format!("section.add-{}", kind.face().trim_end_matches('…').to_lowercase()),
            Action::Transpose(by) if by > 0 => "chart.transpose-up".into(),
            Action::Transpose(_) => "chart.transpose-down".into(),
            Action::TransposeTo => "chart.transpose-to".into(),
            Action::CopyBars => "bars.copy".into(),
            Action::CopyChords => "bars.copy-chords".into(),
            Action::CutNotes => "notes.cut".into(),
            Action::PasteBars => "bars.paste".into(),
            Action::PasteAsNewBars => "bars.paste-new".into(),
            Action::Repeat => "bars.repeat".into(),
            Action::LongRest => "bars.long-rest".into(),
            Action::Pickup(0, _) => "pickup.none".into(),
            Action::Pickup(over, under) => format!("pickup.{over}-{under}"),
            Action::AddBar => "chart.add-bar".into(),
            Action::AddBarBefore => "chart.add-bar-before".into(),
            Action::RemoveBar => "chart.remove-bar".into(),
            Action::RenameSection => "chart.rename-section".into(),
            Action::SectionAgain => "section.again".into(),
            Action::RemoveSection => "section.remove".into(),
            Action::SectionEarlier => "section.earlier".into(),
            Action::SectionLater => "section.later".into(),
            Action::UnlinkSection => "section.unlink".into(),
            Action::Clef(clef) => format!("section.clef-{}", clef_word(clef)),
            Action::Mark(mark) => format!("mark.{}", mark.id()),
            Action::Mix(step) if step > 0 => "mix.piano".into(),
            Action::Mix(_) => "mix.reference".into(),
            Action::Speed(step) if step > 0 => "practise.faster".into(),
            Action::Speed(_) => "practise.slower".into(),
            Action::Loop => "practise.loop".into(),
            Action::Click => "practise.click".into(),
            Action::Plays => "practise.parts".into(),
            Action::Annotate => "view.annotate".into(),
            Action::SaveSnippet => "snippet.save".into(),
            Action::InsertSnippet(n) => format!("snippet.{n}"),
            Action::NewChart => "chart.new".into(),
            Action::ChartSetup => "chart.setup".into(),
            Action::Print => "chart.print".into(),
            Action::PrintParts => "chart.print-parts".into(),
            Action::ShowLyrics => "chart.show-lyrics".into(),
            Action::ShowCues => "chart.show-cues".into(),
            Action::SaveFile => "chart.save-file".into(),
            Action::ShowFor(who) => format!("chart.show-{}", who.id()),
            Action::SaveAs(format) => format!("chart.save-{}", format.extension()),
            Action::CopyChart => "chart.copy".into(),
            Action::CloseTab => "tab.close".into(),
            Action::NextTab => "tab.next".into(),
            Action::PreviousTab => "tab.previous".into(),
            Action::NextSong => "set.next".into(),
            Action::PreviousSong => "set.previous".into(),
            Action::Undo => "edit.undo".into(),
            Action::Redo => "edit.redo".into(),
            Action::Palette => "panel.palette".into(),
            Action::TextPanel => "panel.text".into(),
            Action::Inspector => "panel.inspector".into(),
            Action::CloseSheet => "panel.close".into(),
            Action::ChartOnly => "view.chart-only".into(),
            Action::Hints => "text.hints".into(),
            Action::GoTo => "chart.go-to".into(),
            Action::HearNotes => "notes.hear".into(),
            Action::Help => "window.help".into(),
            Action::Play => "transport.play".into(),
            Action::Stop => "transport.stop".into(),
            Action::PreviousSection => "transport.previous-section".into(),
            Action::NextSection => "transport.next-section".into(),
        }
    }

    /// The action named `id`.
    #[must_use]
    pub fn named(id: &str) -> Option<Action> {
        Action::all().into_iter().find(|action| action.id() == id)
    }

    /// What its button and the `?` sheet say.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Action::Space(SpaceId::Home) => "Home".into(),
            Action::Space(SpaceId::Setlists) => "Setlists".into(),
            Action::Space(SpaceId::Chart) => "Chart".into(),
            Action::Input(mode) => format!("{} input", mode.name()),
            Action::Leave => "Leave input".into(),
            Action::Note(value) => format!("{} note", value_name(value).0),
            Action::Dot => "Dot".into(),
            Action::Tie => "Tie".into(),
            Action::Slur => "Slur".into(),
            Action::Beam => "Beam".into(),
            Action::Tenuto => "Tenuto".into(),
            Action::NoteMark(NoteMark::Cross) => "X notehead (cymbal, hi-hat)".into(),
            Action::NoteMark(NoteMark::Ghost) => "Ghost note".into(),
            Action::NoteMark(NoteMark::Tremolo) => "Tremolo: 1, 2, 3 strokes, then none".into(),
            Action::NoteMark(NoteMark::Staccatissimo) => "Staccatissimo".into(),
            Action::NoteMark(NoteMark::Fall) => "Fall".into(),
            Action::NoteMark(NoteMark::Flam) => "Flam (one small note before)".into(),
            Action::NoteMark(NoteMark::Drag) => "Drag (two small notes before)".into(),
            Action::NoteMark(NoteMark::LetRing) => "Let ring (laissez vibrer)".into(),
            Action::GraceNote => "Grace note a step below".into(),
            Action::Rest => "Rest".into(),
            Action::SilentSpace => "Space: no chord, not drawn (under a melody)".into(),
            Action::Tuplet(notes) => tuplet_name(notes).into(),
            Action::Accidental(-1) => "Flat".into(),
            Action::Accidental(0) => "Natural".into(),
            Action::Accidental(_) => "Sharp".into(),
            Action::Degree(n) => format!("Chord on degree {n}"),
            Action::Push(by) if by.is_late() => format!("Pull: {} late", by.name()),
            Action::Push(by) => format!("Push: {} early", by.name()),
            Action::TypeChord => "Type a chord".into(),
            Action::KeyChange => "Key change".into(),
            Action::Words => "Words".into(),
            Action::Cue => "Cue".into(),
            Action::Frets => "Fretboard shape".into(),
            Action::Dynamic => "Dynamic".into(),
            Action::Articulate(Articulation::Accent) => "Accent".into(),
            Action::Articulate(Articulation::Staccato) => "Staccato".into(),
            Action::Articulate(Articulation::Marcato) => "Marcato".into(),
            Action::Articulate(Articulation::Fermata) => "Fermata".into(),
            Action::Articulate(Articulation::Stop) => "Band stops".into(),
            Action::AddSection(SectionKind::Other) => "A section of your own (name it)".into(),
            Action::AddSection(kind) => {
                let name = kind.name().to_lowercase();
                let article = if name.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" };
                format!("Add {article} {name}")
            }
            Action::Transpose(by) if by > 0 => "Transpose up a semitone".into(),
            Action::Transpose(_) => "Transpose down a semitone".into(),
            Action::TransposeTo => "Transpose to a key".into(),
            Action::CopyBars => "Copy".into(),
            Action::CopyChords => "Copy the chords only".into(),
            Action::CutNotes => "Cut".into(),
            Action::PasteBars => "Paste".into(),
            Action::PasteAsNewBars => "Paste as new bars before".into(),
            Action::Repeat => "Repeat the note, or the bars".into(),
            Action::LongRest => "The selected bars one long rest".into(),
            Action::Pickup(0, _) => "No pickup bar".into(),
            Action::Pickup(over, under) => format!("Pickup bar, {over}/{under} long"),
            Action::AddBar => "Add a bar".into(),
            Action::AddBarBefore => "Add a bar before".into(),
            Action::RemoveBar => "Remove the bar".into(),
            Action::RenameSection => "Rename the section".into(),
            Action::SectionAgain => "The section again (linked)".into(),
            Action::RemoveSection => "Take the section out".into(),
            Action::SectionEarlier => "Move the section earlier".into(),
            Action::SectionLater => "Move the section later".into(),
            Action::UnlinkSection => "Unlink the section".into(),
            Action::Clef(clef) => format!("The section in the {} clef", clef_word(clef)),
            Action::Mark(mark) => mark.label(),
            Action::Mix(step) if step > 0 => "Piano louder".into(),
            Action::Mix(_) => "Piano quieter".into(),
            Action::Speed(step) if step > 0 => "Play faster".into(),
            Action::Speed(_) => "Play slower".into(),
            Action::Loop => "Loop the bars or the section".into(),
            Action::Click => "Click on every beat".into(),
            Action::Plays => "Play the chords, the melody or both".into(),
            Action::Annotate => "Your own marks on the chart".into(),
            Action::SaveSnippet => "Keep the bars as a snippet".into(),
            Action::InsertSnippet(n) => format!("Snippet {n} at the selection"),
            Action::NewChart => "New chart".into(),
            Action::ChartSetup => "Chart setup".into(),
            Action::Print => "Print, or save as PDF".into(),
            Action::PrintParts => "Print every part".into(),
            Action::ShowLyrics => "Show or hide the lyrics".into(),
            Action::ShowCues => "Show or hide the cues".into(),
            Action::SaveFile => "Save as a .kf file".into(),
            Action::ShowFor(crate::shown::ShownFor::Numbers) => "Show the chords in numbers".into(),
            Action::ShowFor(crate::shown::ShownFor::Letters) => "Show the chords in letters".into(),
            Action::ShowFor(who) => who.name().map_or_else(
                || "Show the chart as written".into(),
                |name| format!("Show the chart for {name}").into(),
            ),
            Action::SaveAs(keyflow_export::Format::MusicXml) => "Save as MusicXML".into(),
            Action::SaveAs(keyflow_export::Format::Midi) => "Save as MIDI".into(),
            Action::CopyChart => "Make a copy of the chart".into(),
            Action::CloseTab => "Close the chart".into(),
            Action::NextTab => "Next open chart".into(),
            Action::PreviousTab => "Previous open chart".into(),
            Action::NextSong => "Next song in the set".into(),
            Action::PreviousSong => "Previous song in the set".into(),
            Action::Undo => "Undo".into(),
            Action::Redo => "Redo".into(),
            Action::Palette => "Palette".into(),
            Action::TextPanel => "Text".into(),
            Action::Inspector => "Inspector".into(),
            Action::CloseSheet => "Close the panel".into(),
            Action::ChartOnly => "Only the chart, or everything (a phone)".into(),
            Action::Hints => "Hints in the text".into(),
            Action::GoTo => "Go to a bar or section".into(),
            Action::HearNotes => "Hear notes as you enter them".into(),
            Action::Help => "Keys".into(),
            Action::Play => "Play".into(),
            Action::Stop => "Stop".into(),
            Action::PreviousSection => "Previous section".into(),
            Action::NextSection => "Next section".into(),
        }
    }

    /// Its key, as the `?` sheet writes it. The page's own are the chart
    /// view's (MuseScore's); the window's are Keyflow's.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Action::Space(SpaceId::Home) => "Ctrl+1",
            Action::Space(SpaceId::Setlists) => "Ctrl+Alt+O",
            Action::Space(SpaceId::Chart) => "Ctrl+2",
            Action::Input(InputMode::Text) => "Ctrl+T",
            Action::Input(InputMode::Note) => "N",
            Action::Input(InputMode::Duration) => "Shift+N",
            Action::Input(InputMode::Degrees) => "Shift+M",
            Action::Leave => "Escape",
            Action::Note(value) => ["1", "2", "3", "4", "5", "6", "7"][usize::from(value_name(value).1 - 1)],
            Action::Dot => ".",
            Action::Tie => "T",
            Action::Slur => "S",
            Action::Rest => "0",
            Action::SilentSpace
            | Action::Beam
            | Action::Clef(_)
            | Action::ShowFor(_)
            | Action::ShowLyrics
            | Action::ShowCues
            | Action::PrintParts => "palette",
            Action::Tuplet(notes) => {
                ["Ctrl+2", "Ctrl+3", "Ctrl+4", "Ctrl+5", "Ctrl+6", "Ctrl+7", "Ctrl+8", "Ctrl+9"][usize::from(notes.clamp(2, 9)) - 2]
            }
            Action::Accidental(-1) => "-",
            Action::Accidental(0) => "=",
            Action::Accidental(_) => "+",
            Action::Mark(Mark::Break(Starts::Line)) => "Ctrl+Enter",
            Action::Mark(Mark::Break(Starts::Page)) => "Ctrl+Shift+Enter",
            Action::Mark(Mark::Hairpin(Swell::Crescendo)) => "<",
            Action::Mark(Mark::Hairpin(Swell::Diminuendo)) => ">",
            Action::Degree(_)
            | Action::Mark(_)
            | Action::InsertSnippet(_)
            | Action::LongRest
            | Action::Pickup(..)
            | Action::CopyChords
            | Action::Frets => "palette",
            Action::SaveSnippet => "Ctrl+Shift+S",
            Action::Mix(step) if step > 0 => "]",
            Action::Mix(_) => "[",
            Action::Speed(step) if step > 0 => "Ctrl+Alt+=",
            Action::Speed(_) => "Ctrl+Alt+-",
            Action::Loop => "Ctrl+Alt+L",
            Action::Click => "Ctrl+Alt+K",
            Action::Plays => "Ctrl+Alt+J",
            Action::Annotate => "Ctrl+Alt+P",
            Action::Push(Push::Eighth) => "'",
            Action::Push(Push::Sixteenth) => "\"",
            Action::Push(Push::LateEighth | Push::LateSixteenth) => "palette",
            Action::TypeChord => "Ctrl+K",
            Action::KeyChange => "K",
            Action::Words => "Ctrl+L",
            Action::Cue => "Ctrl+E",
            Action::Dynamic => "Ctrl+D",
            Action::Articulate(Articulation::Accent) => "Shift+V",
            Action::Articulate(Articulation::Staccato) => "Shift+S",
            Action::Articulate(Articulation::Marcato) => "Shift+O",
            Action::Tenuto | Action::NoteMark(_) | Action::GraceNote | Action::Articulate(Articulation::Fermata | Articulation::Stop) => {
                "palette"
            }
            Action::AddSection(_) => "palette",
            Action::Transpose(by) if by > 0 => "Ctrl+Shift+↑",
            Action::Transpose(_) => "Ctrl+Shift+↓",
            Action::TransposeTo => "Ctrl+Shift+K",
            Action::CopyBars => "Ctrl+C",
            Action::CutNotes => "Ctrl+X",
            Action::PasteBars => "Ctrl+V",
            Action::PasteAsNewBars => "Ctrl+Shift+V",
            Action::Repeat => "R",
            Action::AddBar => "Insert",
            Action::AddBarBefore => "Shift+Insert",
            Action::RemoveBar => "Ctrl+Delete",
            Action::RenameSection => "Enter",
            Action::SectionAgain => "Ctrl+D",
            Action::RemoveSection => "Ctrl+Shift+Delete",
            Action::SectionEarlier => "Ctrl+Alt+↑",
            Action::SectionLater => "Ctrl+Alt+↓",
            Action::UnlinkSection => "Ctrl+U",
            Action::NewChart => "Ctrl+N",
            Action::ChartSetup => "Ctrl+Alt+N",
            Action::Print => "Ctrl+P",
            Action::SaveFile => "Ctrl+Alt+S",
            Action::SaveAs(keyflow_export::Format::MusicXml) => "Ctrl+Alt+X",
            Action::SaveAs(keyflow_export::Format::Midi) => "Ctrl+Alt+M",
            Action::CopyChart => "Ctrl+Alt+D",
            Action::CloseTab => "Ctrl+W",
            Action::NextTab => "Ctrl+Tab",
            Action::PreviousTab => "Ctrl+Shift+Tab",
            Action::NextSong => "Ctrl+Alt+PageDown",
            Action::PreviousSong => "Ctrl+Alt+PageUp",
            Action::Undo => "Ctrl+Z",
            Action::Redo => "Ctrl+Shift+Z",
            Action::Palette => "Ctrl+B",
            Action::TextPanel => "Ctrl+Alt+T",
            Action::Inspector => "Ctrl+I",
            Action::CloseSheet => "Escape",
            Action::ChartOnly => "Ctrl+Alt+F",
            Action::Hints => "Ctrl+Alt+H",
            Action::GoTo => "Ctrl+F",
            Action::HearNotes => "Ctrl+Alt+E",
            Action::Help => "?",
            Action::Play => "Space",
            Action::Stop => "Shift+Space",
            Action::PreviousSection => "Ctrl+Alt+←",
            Action::NextSection => "Ctrl+Alt+→",
        }
    }

    /// Its second key in a browser, when its own is one the browser keeps
    /// (the tab and window keys, which a page can't take) or may use for its
    /// tabs. Alt+Shift and a letter or digit, read by the key's place on the
    /// keyboard ([`Action::for_web_key`]): no browser binds them, and on a
    /// Mac Option doesn't change what they are.
    #[must_use]
    pub fn web_key(self) -> Option<&'static str> {
        match self {
            Action::Input(InputMode::Text) => Some("Alt+Shift+T"),
            Action::NewChart => Some("Alt+Shift+N"),
            Action::CloseTab => Some("Alt+Shift+W"),
            Action::NextTab => Some("Alt+Shift+X"),
            Action::PreviousTab => Some("Alt+Shift+Z"),
            Action::Space(SpaceId::Home) => Some("Alt+Shift+1"),
            Action::Space(SpaceId::Chart) => Some("Alt+Shift+2"),
            Action::Tuplet(3) => Some("Alt+Shift+3"),
            _ => None,
        }
    }

    /// The key to tell a person where they are: in a browser its second key
    /// when it has one ([`Action::web_key`]), else its own.
    #[must_use]
    pub fn key_on(self, web: bool) -> &'static str {
        if web {
            self.web_key().unwrap_or_else(|| self.key())
        } else {
            self.key()
        }
    }

    /// [`Action::key_on`] where this is running.
    #[must_use]
    pub fn key_here(self) -> &'static str {
        self.key_on(cfg!(target_arch = "wasm32"))
    }

    /// `name` with the key that does this after it, as a tooltip says it:
    /// `Tie (T)`, or `name` alone when no key does.
    #[must_use]
    pub fn tip(self, name: &str) -> String {
        match self.key_here() {
            "palette" | "" => name.to_owned(),
            key => format!("{name} ({key})"),
        }
    }

    /// The action a browser's second key asks for ([`Action::web_key`]):
    /// Alt and Shift held, no Ctrl or ⌘, `code` the key's place
    /// (`KeyT`, `Digit1`).
    #[must_use]
    pub fn for_web_key(code: &str, ctrl: bool, alt: bool, shift: bool) -> Option<Action> {
        if !(alt && shift && !ctrl) {
            return None;
        }
        Action::all().into_iter().find(|action| {
            action.web_key().is_some_and(|key| {
                let last = key.rsplit('+').next().unwrap_or_default();
                let place = if last.len() == 1 && last.as_bytes()[0].is_ascii_digit() {
                    format!("Digit{last}")
                } else {
                    format!("Key{last}")
                };
                place == code
            })
        })
    }

    /// What it does.
    #[must_use]
    pub fn does(self) -> Does {
        use ChartViewAction as V;
        let page = Does::Page;
        match self {
            Action::Input(InputMode::Text) => page(V::NoteInputViaSyntax),
            Action::Input(InputMode::Note) => page(V::NoteInputByName),
            Action::Input(InputMode::Duration) => page(V::NoteInputByDuration),
            Action::Input(InputMode::Degrees) => Does::Own,
            Action::Leave => page(V::LeaveChartInput),
            Action::Note(value) => page(V::ChooseLength {
                digit: value_name(value).1,
            }),
            Action::Dot => page(V::ToggleDot),
            Action::Tie => page(V::ToggleTie),
            Action::Slur => page(V::ToggleSlur),
            Action::Beam => page(V::ToggleBeam),
            Action::Tenuto => page(V::ToggleTenuto),
            Action::NoteMark(mark) => page(V::ToggleNoteMark { mark }),
            Action::GraceNote => page(V::AddGraceNote),
            Action::Rest => page(V::EnterRest),
            Action::SilentSpace => page(V::EnterSpace),
            Action::Tuplet(notes) => page(V::MakeTuplet { notes }),
            Action::Accidental(by) => page(V::SetAccidental { by }),
            Action::Push(by) => page(V::TogglePush { by }),
            Action::TypeChord => page(V::TypeChord),
            Action::KeyChange => page(V::TypeKeyChange),
            Action::Words => page(V::TypeWords),
            Action::Cue => page(V::TypeCue),
            Action::Frets => page(V::TypeFrets),
            Action::Dynamic => page(V::TypeDynamic),
            Action::AddBar => page(V::InsertBar),
            Action::AddBarBefore => page(V::InsertBarBefore),
            Action::RemoveBar => page(V::ChartRemoveBar),
            Action::RenameSection => page(V::RenameSection),
            Action::Palette => Does::Slots(SlotAction::Toggle { slot: Slot::Left }),
            Action::TextPanel => Does::Slots(SlotAction::ShowPart {
                slot: Slot::Right,
                part: parts::TEXT,
            }),
            Action::Inspector => Does::Slots(SlotAction::ShowPart {
                slot: Slot::Right,
                part: parts::INSPECTOR,
            }),
            Action::Space(_)
            | Action::Degree(_)
            | Action::Help
            | Action::Hints
            | Action::GoTo
            | Action::HearNotes
            | Action::Play
            | Action::Stop
            | Action::ChartOnly
            | Action::PreviousSection
            | Action::NextSection
            | Action::SectionAgain
            | Action::RemoveSection
            | Action::SectionEarlier
            | Action::SectionLater
            | Action::UnlinkSection
            | Action::Clef(_)
            | Action::Mark(_)
            | Action::SaveSnippet
            | Action::InsertSnippet(_)
            | Action::NewChart
            | Action::ChartSetup
            | Action::Print
            | Action::PrintParts
            | Action::ShowLyrics
            | Action::ShowCues
            | Action::SaveFile
            | Action::SaveAs(_)
            | Action::ShowFor(_)
            | Action::CopyChart
            | Action::CloseTab
            | Action::NextTab
            | Action::PreviousTab
            | Action::NextSong
            | Action::PreviousSong
            | Action::CloseSheet
            | Action::Articulate(_)
            | Action::AddSection(_)
            | Action::Transpose(_)
            | Action::TransposeTo
            | Action::CopyBars
            | Action::CopyChords
            | Action::CutNotes
            | Action::PasteBars
            | Action::PasteAsNewBars
            | Action::Repeat
            | Action::LongRest
            | Action::Pickup(..)
            | Action::Undo
            | Action::Redo
            | Action::Speed(_)
            | Action::Loop
            | Action::Click
            | Action::Plays
            | Action::Annotate
            | Action::Mix(_) => Does::Own,
        }
    }

    /// Whether its key does it with no chart on show (Home, the setlists):
    /// there a chart that is open is out of sight, and isn't edited.
    #[must_use]
    pub fn off_the_chart(self) -> bool {
        matches!(
            self,
            Action::Space(_)
                | Action::NewChart
                | Action::CloseTab
                | Action::NextTab
                | Action::PreviousTab
                | Action::NextSong
                | Action::PreviousSong
                | Action::CloseSheet
                | Action::Play
                | Action::Stop
                | Action::Mix(_)
                | Action::Speed(_)
                | Action::Click
                | Action::Help
        )
    }

    /// The window's own keys: what Keyflow binds before the page's.
    /// `key` as the window names it (`b`, `?`, ` `), Ctrl meaning ⌘ too.
    #[must_use]
    pub fn for_window_key(key: &str, ctrl: bool, alt: bool, shift: bool) -> Option<Action> {
        let lower = key.to_lowercase();
        match (lower.as_str(), ctrl, alt, shift) {
            ("1", true, false, _) => Some(Action::Space(SpaceId::Home)),
            ("2", true, false, _) => Some(Action::Space(SpaceId::Chart)),
            ("o", true, true, _) => Some(Action::Space(SpaceId::Setlists)),
            ("pagedown", true, true, _) => Some(Action::NextSong),
            ("pageup", true, true, _) => Some(Action::PreviousSong),
            ("b", true, false, false) => Some(Action::Palette),
            ("n", true, false, false) => Some(Action::NewChart),
            ("n", true, true, _) => Some(Action::ChartSetup),
            ("w", true, false, false) => Some(Action::CloseTab),
            ("tab", true, false, false) => Some(Action::NextTab),
            ("tab", true, false, true) => Some(Action::PreviousTab),
            ("p", true, false, false) => Some(Action::Print),
            ("s", true, true, _) => Some(Action::SaveFile),
            ("x", true, true, _) => Some(Action::SaveAs(keyflow_export::Format::MusicXml)),
            ("m", true, true, _) => Some(Action::SaveAs(keyflow_export::Format::Midi)),
            ("d", true, true, _) => Some(Action::CopyChart),
            ("c", true, false, false) => Some(Action::CopyBars),
            ("x", true, false, false) => Some(Action::CutNotes),
            ("v", true, false, false) => Some(Action::PasteBars),
            ("v", true, false, true) => Some(Action::PasteAsNewBars),
            ("v", false, false, true) => Some(Action::Articulate(Articulation::Accent)),
            ("s", false, false, true) => Some(Action::Articulate(Articulation::Staccato)),
            ("o", false, false, true) => Some(Action::Articulate(Articulation::Marcato)),
            ("r", false, false, _) => Some(Action::Repeat),
            ("m", false, false, true) => Some(Action::Input(InputMode::Degrees)),
            ("z", true, false, false) => Some(Action::Undo),
            ("z", true, false, true) | ("y", true, false, false) => Some(Action::Redo),
            ("s", true, false, true) => Some(Action::SaveSnippet),
            ("[", false, false, _) => Some(Action::Mix(1)),
            ("]", false, false, _) => Some(Action::Mix(-1)),
            ("=" | "+", true, true, _) => Some(Action::Speed(1)),
            ("-", true, true, _) => Some(Action::Speed(-1)),
            ("l", true, true, _) => Some(Action::Loop),
            ("k", true, true, _) => Some(Action::Click),
            ("j", true, true, _) => Some(Action::Plays),
            ("p", true, true, _) => Some(Action::Annotate),
            ("t", true, true, _) => Some(Action::TextPanel),
            ("i", true, false, false) => Some(Action::Inspector),
            ("h", true, true, _) => Some(Action::Hints),
            ("f", true, false, false) => Some(Action::GoTo),
            ("enter", true, false, false) => Some(Action::Mark(Mark::Break(Starts::Line))),
            ("enter", true, false, true) => Some(Action::Mark(Mark::Break(Starts::Page))),
            ("e", true, true, _) => Some(Action::HearNotes),
            // With a beat, a bar or notes selected, a dynamic's
            // ([`crate::state::Keyflow::press`]).
            ("d", true, false, false) => Some(Action::SectionAgain),
            ("<", false, false, _) => Some(Action::Mark(Mark::Hairpin(Swell::Crescendo))),
            (">", false, false, _) => Some(Action::Mark(Mark::Hairpin(Swell::Diminuendo))),
            ("u", true, false, false) => Some(Action::UnlinkSection),
            ("delete", true, false, true) => Some(Action::RemoveSection),
            ("arrowup", true, false, true) => Some(Action::Transpose(1)),
            ("arrowdown", true, false, true) => Some(Action::Transpose(-1)),
            ("k", true, false, true) => Some(Action::TransposeTo),
            ("arrowup", true, true, _) => Some(Action::SectionEarlier),
            ("arrowdown", true, true, _) => Some(Action::SectionLater),
            ("f", true, true, _) => Some(Action::ChartOnly),
            ("arrowleft", true, true, _) => Some(Action::PreviousSection),
            ("arrowright", true, true, _) => Some(Action::NextSection),
            ("?", false, false, _) => Some(Action::Help),
            (" ", false, false, false) => Some(Action::Play),
            (" ", false, false, true) => Some(Action::Stop),
            _ => None,
        }
    }
}
