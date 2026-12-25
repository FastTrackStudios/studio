//! What a key asks of the chart shown: its view's actions, by name, so a
//! key bound in the keymap's `chart` context, `session do chart_view.…`
//! and MCP all do the same thing.
//!
//! Each is relative to what the chart shows, as MuseScore's keys are: in
//! a note input mode an arrow moves the input's cursor, in Normal mode the
//! selection; a letter is a note in note input, and starts a chord symbol
//! on a selected beat in Normal mode. What one changes is the chart view's
//! own state (the selection, the input mode, what's being typed), and the
//! edit it makes, if any, is a [`crate::ChartAction`]. Text typed into a
//! chord, a key, words or Keyflow syntax isn't here: a field's typing
//! stays the field's.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What duration mode enters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Enters {
    #[default]
    Notes,
    /// The key's own chord on each degree.
    Chords,
    /// Rhythmic slashes.
    Rhythms,
}

/// What kind of chord stands on a root.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChordShape {
    #[default]
    Major,
    Minor,
    Seventh,
    MajorSeventh,
    MinorSeventh,
    Sus4,
    Sus2,
    AddNine,
    MinorAddNine,
    Sixth,
    MinorSixth,
    Diminished,
    HalfDiminished,
    Augmented,
    Ninth,
    MinorNinth,
}

impl ChordShape {
    /// It after the root, as a chart writes it.
    #[must_use]
    pub const fn quality(self) -> &'static str {
        match self {
            Self::Major => "",
            Self::Minor => "m",
            Self::Seventh => "7",
            Self::MajorSeventh => "maj7",
            Self::MinorSeventh => "m7",
            Self::Sus4 => "sus4",
            Self::Sus2 => "sus2",
            Self::AddNine => "add9",
            Self::MinorAddNine => "madd9",
            Self::Sixth => "6",
            Self::MinorSixth => "m6",
            Self::Diminished => "dim",
            Self::HalfDiminished => "m7b5",
            Self::Augmented => "aug",
            Self::Ninth => "9",
            Self::MinorNinth => "m9",
        }
    }
}

/// A chart view's action, as JSON `{"action": "step_chart", "by": 1}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ChartViewAction {
    /// Note input by note name (N; MuseScore's): a duration, then a
    /// letter. Again, back to Normal mode.
    NoteInputByName,
    /// Note input by duration (M, Shift+N): the pitch, then the duration.
    NoteInputByDuration,
    /// Keyflow's syntax typed at the cursor (Ctrl+T).
    NoteInputViaSyntax,
    /// Duration mode (Shift+M): a length chosen, then the key's degrees, 1
    /// to 7, entered as notes or chords; or the lengths alone, as rhythms.
    /// While it's on ↑ ↓ step along the scale, - and + are half steps, and
    /// both, an octave, W and Q change the note just entered.
    NoteInputByDegree { enters: Enters },
    /// In duration mode a degree of the key, 1 to 7, in the octave closest
    /// to the note before, or `octave` octaves from it.
    EnterDegree {
        degree: u8,
        #[serde(default)]
        octave: i8,
    },
    /// In duration mode, for chords: the chord on a degree of the key in a
    /// shape of its own (none: the key's), its root `sign` half steps off.
    EnterShape {
        degree: u8,
        #[serde(default)]
        shape: Option<ChordShape>,
        #[serde(default)]
        sign: i8,
    },
    /// The duration by its digit (1 a 64th, 5 a quarter, 7 a whole), in every
    /// mode: in duration mode too, where a digit alone is a degree.
    ChooseLength { digit: u8 },
    /// Out of note input; in Normal mode, nothing selected (Escape).
    LeaveChartInput,
    /// The input's cursor `by` notes on (back below zero); in Normal mode
    /// the selection by beat, bar or section (→, ←).
    StepChart { by: i32 },
    /// By bar (Ctrl+→, Ctrl+←).
    StepChartBar { by: i32 },
    /// The selection reaching `by` bars further (Shift+→, Shift+←); in
    /// note input, as [`ChartViewAction::StepChart`].
    ExtendChartSelection { by: i32 },
    /// The notes selected reaching to the end of the bar, then of the one
    /// after (Ctrl+Shift+→), or back to its start (Ctrl+Shift+←); bars
    /// selected, by one more; in note input, as [`ChartViewAction::StepChartBar`].
    ExtendChartSelectionBar { by: i32 },
    /// The selection reaching back to the chart's start (Ctrl+Shift+Home).
    ExtendChartToFirst,
    /// The selection reaching on to the chart's end (Ctrl+Shift+End).
    ExtendChartToLast,
    /// Every bar of the chart selected (Ctrl+A).
    SelectWholeChart,
    /// Every note of the chord a note is selected of (Ctrl+Alt+A).
    SelectWholeChord,
    /// Every note of the chart's melodies of the pitch selected; for a rest,
    /// every rest as long.
    SelectSimilarNotes,
    /// The notes like the one pressed first, in the bars selected.
    SelectSimilarInRange,
    /// The input's cursor to the chart's first or last note (Ctrl+Home, Ctrl+End).
    ChartToFirst,
    /// The input's cursor to the chart's last note (Ctrl+End).
    ChartToLast,
    /// The note a semitone up or down (↑, ↓).
    StepPitch { up: bool },
    /// The note an octave up or down (Ctrl+↑, Ctrl+↓).
    StepOctave { up: bool },
    /// The note a step of the key up or down (Alt+Shift+↑, Alt+Shift+↓).
    StepDiatonic { up: bool },
    /// The chord's quality stepped (Alt+↑, Alt+↓), in any mode.
    StepQuality { up: bool },
    /// The note spelled the other way (J: C♯ for D♭).
    RespellNote,
    /// A digit (1 to 7): in note input the duration (1 a 64th, 5 a
    /// quarter, 7 a whole); in Normal mode the length of the notes selected,
    /// a kick on a beat of slashes, or a chord by degree on an empty beat.
    ChartDigit { digit: u8 },
    /// Notes into voice `voice`, from 1 (Ctrl+Alt+1 to 4); the notes selected
    /// moved to it.
    SetVoice { voice: u8 },
    /// Voices 1 and 2 exchanged in the bars selected.
    ExchangeVoices,
    /// A note `interval` above the chord's top note (Alt+1 to 9, 0 a tenth);
    /// below zero, that far under its lowest (Alt+Shift+2 to 9, 0).
    AddInterval { interval: i8 },
    /// The selected note or chord again at the cursor, as long; the notes
    /// selected again after themselves (R).
    RepeatNote,
    /// The notes selected kept to paste (Ctrl+C).
    ChartCopy,
    /// The notes selected kept to paste, and made rests (Ctrl+X).
    ChartCut,
    /// The notes kept written from the note or beat selected (Ctrl+V).
    ChartPaste,
    /// The notes copied, pasted at half their length (Ctrl+Shift+Q).
    ChartPasteHalf,
    /// The notes copied, pasted at double their length (Ctrl+Shift+W).
    ChartPasteDouble,
    /// What was copied before pasted at the notes selected, and they copied
    /// in its place (Ctrl+Shift+X).
    ChartSwap,
    /// A slur over the notes selected, or away (S).
    ToggleSlur,
    /// One beam over the notes selected in place of the meter's, a note
    /// alone by itself, or the meter's again.
    ToggleBeam,
    /// The notes selected held their full length, or not.
    ToggleTenuto,
    /// A note's own `mark` on the notes selected, or away: an X for a head,
    /// a ghost note's parentheses, a tremolo (one stroke, two, three, then
    /// none), a staccatissimo's wedge, a fall, a drum's flam or drag (one
    /// in place of the other), or a cymbal left to ring.
    ToggleNoteMark { mark: crate::NoteMark },
    /// A grace note a step below each note selected, or away.
    AddGraceNote,
    /// The stems of the notes selected turned the other way, or back (X);
    /// notes under one beam turn together.
    FlipStem,
    /// Re-pitch on or off (Ctrl+Shift+I): letters give the notes from the
    /// cursor new pitches, their rhythm kept.
    ToggleRepitch,
    /// `notes` (2 to 9) in the time of the duration chosen, or of each note
    /// selected (Ctrl+2 to 9).
    MakeTuplet { notes: u8 },
    /// The duration dotted (.).
    ToggleDot,
    /// The note twice as long, or half (W, Q).
    DoubleDuration,
    /// The note half as long (Q).
    HalveDuration,
    /// The note a dot longer or shorter (Shift+W, Shift+Q).
    LengthenNote,
    /// The note a dot shorter (Shift+Q).
    ShortenNote,
    /// The next note flat (-1), sharp (1) or natural (0) (-, +, =).
    SetAccidental { by: i8 },
    /// A rest (0).
    EnterRest,
    /// A space on chord symbols (`s4`): silent and not drawn, left to a
    /// melody written over the bar.
    EnterSpace,
    /// The note tied to the next (T).
    ToggleTie,
    /// In note input the note before the cursor out; in Normal mode a rest
    /// on the beat, or the bar out (Delete).
    ChartDelete,
    /// The selected bars out (Ctrl+Delete; MuseScore's "remove selected
    /// measures"); of notes selected that are part of a bar, them, and the
    /// later ones moved up into their place.
    ChartRemoveBar,
    /// A note `letter` (A to G) in note input; on a beat in Normal mode, a
    /// chord symbol begun with it.
    ChartLetter { letter: char },
    /// A note `letter` added to the chord (Shift+A to G); on a beat in
    /// Normal mode, a chord symbol begun with it.
    AddToChord { letter: char },
    /// In note input, the key `note` of a MIDI keyboard (60 is middle C)
    /// entered at the cursor, spelled by the key signature; with `add`,
    /// added to the chord just entered (a key pressed while another is held).
    EnterPitch {
        note: u8,
        #[serde(default)]
        add: bool,
    },
    /// In note input, a note `letter` (A to G) put in before what is at the
    /// cursor, the later notes of its voice moved on (Ctrl+Shift+A to G).
    InsertNote { letter: char },
    /// Note input onto notes instead of chord symbols, or back (Y).
    SwitchNoteTarget,
    /// A chord symbol typed on the selected beat (Ctrl+K).
    TypeChord,
    /// A key change typed from the selected bar (K).
    TypeKeyChange,
    /// Words typed for the selected bar (Ctrl+L).
    TypeWords,
    /// A cue typed for the selected bar (Ctrl+E): words for the band, or
    /// `@drums Fill` an instrument's.
    TypeCue,
    /// How the selected chord is held typed, a fret for each string, the
    /// shape its diagram has there to start from.
    TypeFrets,
    /// A dynamic typed on the selected beat, or where the notes selected
    /// start (Ctrl+D): `mf`.
    TypeDynamic,
    /// In note input, the selected chord accented or short, or not (Shift+V,
    /// Shift+S): what's on comes off.
    ToggleChordMark { articulation: crate::Articulation },
    /// The selected chord, or every chord of the bars selected, written in
    /// beat slashes or in its note value, whichever it isn't (/); of notes
    /// selected, rhythmic slashes as long, and back.
    ToggleSpelling,
    /// The bars of the notes selected with their values split, tied, where
    /// the meter groups its beats, sounding the same.
    RegroupRhythms,
    /// Each note selected held through the rests after it, up to the next
    /// note of its voice (Alt+W).
    ExtendToNextNote,
    /// The chord on the selected beat pushed an eighth early (') or a
    /// sixteenth ("), or late by one, or back on its beat.
    TogglePush {
        #[serde(default)]
        by: crate::Push,
    },
    /// A bar added after the selected one (Insert).
    InsertBar,
    /// A bar added before the selected one, in its section (Shift+Insert).
    InsertBarBefore,
    /// The selected section's name typed (Enter).
    RenameSection,
}
