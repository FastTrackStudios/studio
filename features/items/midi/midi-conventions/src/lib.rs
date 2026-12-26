//! How a click, a count-in, spoken guide cues and a chart are written as
//! MIDI items. There's no click, guide or chart kind of item: each is a
//! MIDI item ([`midi_item`]) whose notes follow these conventions, and
//! whose role and non-note data sit in its item data under the names here.
//! The generators that write them (old Studio's `engine-domain/src/guide/`
//! and `keyflow/from_chart.rs`) port as implementations over this.
//!
//! The note layout is the guide that plays today (`engine-domain/src/guide/
//! engine/midi.rs` at `6985ad98f`), which its sample library is keyed by
//! (`guide/engine/samples/library.rs:50`). The copy in `features/music`
//! (`chord-chart/src/guide/midi_map.rs`, from the old `keyflow-proto`)
//! differs on two cues (Turnaround 101, no End); this one wins because it's
//! the one that plays. See `../README.md`.

use item::{KindData, KindValue};
use midi_item::{Body, Event, Note, TICKS_PER_QUARTER, TextKind};

/// What a MIDI item is for: what a generator writes and clears (old
/// Studio's guide scopes, `guide/mod.rs:38`), and how a view labels it.
/// Kept in the item's data under [`ROLE`]; a MIDI item without one is
/// ordinary music.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The click: [`click`] notes.
    Click,
    /// The spoken count: [`count`] notes.
    Count,
    /// The spoken section cues: [`Cue`] notes.
    Guide,
    /// The chart's chords: [`chart`] notes, chord symbols and sections as
    /// text events, and the chart's source in [`chart::SOURCE`].
    Chart,
    /// The song's sung lines: [`lyrics`] events, no notes.
    Lyrics,
    /// A part of the chart on a track of its own (its hits, its melodies,
    /// its bass, an instrument's cues), cut from the chart's item and made
    /// again with it: read, never sounded.
    ChartPart,
    /// Where the drums hit, for the lights (`drum-hits`): a note each, at
    /// its hit, its pitch the drum's (kick 36, snare 38…), its velocity the
    /// hit's strength. On a drum's track in the lighting (Ignition)
    /// folder: read, never sounded.
    DrumHits,
}

/// The item data field that holds a MIDI item's [`Role`].
pub const ROLE: &str = "role";

impl Role {
    const ALL: [(Role, &'static str); 7] = [
        (Role::Click, "click"),
        (Role::Count, "count"),
        (Role::Guide, "guide"),
        (Role::Chart, "chart"),
        (Role::Lyrics, "lyrics"),
        (Role::ChartPart, "chart-part"),
        (Role::DrumHits, "drum-hits"),
    ];

    pub fn name(self) -> &'static str {
        Role::ALL.iter().find(|(role, _)| *role == self).expect("every role is listed").1
    }

    pub fn named(name: &str) -> Option<Role> {
        Role::ALL.iter().find(|(_, n)| *n == name).map(|(role, _)| *role)
    }

    /// The role an item's data gives it, if any.
    pub fn of(data: &KindData) -> Option<Role> {
        match data.get(ROLE)? {
            KindValue::Text(name) => Role::named(name),
            KindValue::Flag(_) | KindValue::Number(_) => None,
        }
    }

    /// `data` with this role written in.
    pub fn write_into(self, data: &mut KindData) {
        data.insert(ROLE.into(), KindValue::Text(self.name().into()));
    }
}

/// How long a click, count or cue note lasts, in ticks: a quarter of a
/// quarter note, or half the gap to the next if that's shorter
/// (`guide/mod.rs:119`, `TRIGGER_QN`).
pub const TRIGGER_LENGTH: i64 = TICKS_PER_QUARTER / 4;

/// The length of a trigger note starting at `start` with the next one at
/// `next`: [`TRIGGER_LENGTH`], or half the gap, at least a tick.
pub fn trigger_length(start: i64, next: Option<i64>) -> i64 {
    next.map_or(TRIGGER_LENGTH, |next| TRIGGER_LENGTH.min((next - start) / 2)).max(1)
}

/// **Reproduces old Studio's reference renders; never used in a project.**
/// The channel (0-based) of a click, count or cue note old Studio played a
/// frame before its own, a fault of its renderer: it placed an event at the floor of
/// `(time − block start) × rate` over 1,024-frame blocks
/// (`daw-standalone/src/audio_engine/render/midi.rs:50` at `6985ad98f`), and
/// float error left some times a hair under their frame. The guide
/// generator writes such notes on this channel and the guide's instrument
/// starts their sound a frame in, so it renders what old Studio rendered,
/// only when asked to (`guide::Options::old_placement`, which the reference
/// comparison alone sets). Every guide note in a project is on channel 0.
pub const EARLY_CHANNEL: u8 = 1;

/// The click (`guide/engine/midi.rs:7-11`, `:229`). A sampler plays the
/// sound for each note; which sound is the click track's instrument's.
pub mod click {
    /// The first beat of a bar.
    pub const ACCENT: u8 = 60;
    pub const BEAT: u8 = 61;
    pub const EIGHTH: u8 = 62;
    pub const SIXTEENTH: u8 = 63;
    pub const TRIPLET: u8 = 65;
    /// Short sine clicks on their sounding pitches, A6 and A5.
    pub const HIGH_TONE: u8 = 93;
    pub const LOW_TONE: u8 = 81;
    pub const ACCENT_VELOCITY: u8 = 112;
    pub const VELOCITY: u8 = 96;
    /// Below this tempo an automatic click plays eighths (`midi.rs:185`).
    pub const EIGHTHS_BELOW_BPM: f64 = 75.0;
}

/// The spoken count, "one" to "eight" (`guide/engine/midi.rs:14`, `:125`).
pub mod count {
    /// The note that says `n`, 1 to 8.
    pub fn note(n: u8) -> Option<u8> {
        (1..=8).contains(&n).then(|| 71 + n)
    }

    /// Which number a note says.
    pub fn number(note: u8) -> Option<u8> {
        (72..=79).contains(&note).then(|| note - 71)
    }

    /// A count note under a spoken cue (within a millisecond) is kept at
    /// this velocity, so the cue is heard instead.
    pub const UNDER_CUE_VELOCITY: u8 = 1;
    pub const VELOCITY: u8 = 96;
}

/// A spoken section cue, its note (C6 up) and its sample's name
/// (`guide/engine/midi.rs:23-45`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    Verse,
    Chorus,
    Bridge,
    Intro,
    Outro,
    Instrumental,
    PreChorus,
    PostChorus,
    Breakdown,
    Interlude,
    Tag,
    Ending,
    Solo,
    Vamp,
    Turnaround,
    Refrain,
    Rap,
    Acapella,
    Exhortation,
}

impl Cue {
    const ALL: [(Cue, &'static str); 19] = [
        (Cue::Verse, "Verse"),
        (Cue::Chorus, "Chorus"),
        (Cue::Bridge, "Bridge"),
        (Cue::Intro, "Intro"),
        (Cue::Outro, "Outro"),
        (Cue::Instrumental, "Instrumental"),
        (Cue::PreChorus, "Pre-Chorus"),
        (Cue::PostChorus, "Post-Chorus"),
        (Cue::Breakdown, "Breakdown"),
        (Cue::Interlude, "Interlude"),
        (Cue::Tag, "Tag"),
        (Cue::Ending, "Ending"),
        (Cue::Solo, "Solo"),
        (Cue::Vamp, "Vamp"),
        (Cue::Turnaround, "Turnaround"),
        (Cue::Refrain, "Refrain"),
        (Cue::Rap, "Rap"),
        (Cue::Acapella, "Acapella"),
        (Cue::Exhortation, "Exhortation"),
    ];

    /// Its note: 84 (Verse) to 102 (Exhortation), in the order above.
    pub fn note(self) -> u8 {
        84 + Cue::ALL.iter().position(|(cue, _)| *cue == self).expect("every cue is listed") as u8
    }

    pub fn from_note(note: u8) -> Option<Cue> {
        Cue::ALL.get(usize::from(note.checked_sub(84)?)).map(|(cue, _)| *cue)
    }

    /// Its sample's name (`Guide/<voice> - <name>.wav`).
    pub fn name(self) -> &'static str {
        Cue::ALL.iter().find(|(cue, _)| *cue == self).expect("every cue is listed").1
    }

    /// From a section's name as charts and markers spell it.
    pub fn named(name: &str) -> Option<Cue> {
        let name = match name {
            "Pre Chorus" => "Pre-Chorus",
            "Post Chorus" => "Post-Chorus",
            "End" => "Ending",
            other => other,
        };
        Cue::ALL.iter().find(|(_, n)| *n == name).map(|(cue, _)| *cue)
    }

    pub const VELOCITY: u8 = 96;
}

/// A chart, reflected as MIDI (`keyflow/from_chart.rs:353-395`): one note
/// per chord tone, a text event per chord symbol, a marker per section, a
/// key signature and a `KEY:` text per key change. The sections are also
/// regions on the project's section lane (`marker`'s), as old Studio
/// stamped them; the key track itself is `features/music`'s.
pub mod chart {
    use super::*;

    /// The octave chord roots sit in: root notes 60 to 71.
    pub const CHORD_OCTAVE: u8 = 4;
    pub const VELOCITY: u8 = 85;
    pub const CHANNEL: u8 = 0;
    /// The item data field holding the chart's source, as `.kf` text: old
    /// Studio's project ext state `FTS`/`chart_text`
    /// (`setlist/service/mod.rs:57`), now on the chart's own item.
    pub const SOURCE: &str = "chart:source";
    /// Set by a shared document on a chart whose [`SOURCE`] two people changed
    /// at once: the text holds both changes and the MIDI doesn't, until the
    /// chart is laid from the text again (`session_chart::together`). Never
    /// written to a file.
    pub const MERGED: &str = "chart:merged";
    /// The prefix of a key change's text event (the old MIDI importer reads
    /// `KEY: Em`, `keyflow-lang/src/midi/import/midi_import.rs:1604`).
    pub const KEY_PREFIX: &str = "KEY: ";

    /// The notes of a chord: its root (`root` semitones above C, 0 to 11)
    /// in [`CHORD_OCTAVE`], then each of `intervals` above it, from `start`
    /// for `length` ticks. `None` if a tone would be above 127.
    pub fn chord(root: u8, intervals: &[u8], start: i64, length: i64) -> Option<Vec<Note>> {
        let root = (CHORD_OCTAVE + 1) * 12 + (root % 12);
        core::iter::once(0)
            .chain(intervals.iter().copied())
            .map(|interval| {
                let pitch = root.checked_add(interval).filter(|pitch| *pitch <= 127)?;
                Some(Note {
                    channel: CHANNEL,
                    ..Note::new(start, length, pitch, VELOCITY)
                })
            })
            .collect()
    }

    /// A chord symbol, at `at` ticks.
    pub fn symbol(at: i64, symbol: &str) -> Event {
        Event {
            at,
            body: Body::Text {
                kind: TextKind::Text,
                text: symbol.into(),
            },
        }
    }

    /// A section's start (its name as the chart spells it).
    pub fn section(at: i64, name: &str) -> Event {
        Event {
            at,
            body: Body::Text {
                kind: TextKind::Marker,
                text: name.into(),
            },
        }
    }

    /// A key change: its signature and its name ("Eb major").
    pub fn key(at: i64, sharps: i8, minor: bool, name: &str) -> [Event; 2] {
        [
            Event {
                at,
                body: Body::Key { sharps, minor },
            },
            Event {
                at,
                body: Body::Text {
                    kind: TextKind::Text,
                    text: format!("{KEY_PREFIX}{name}"),
                },
            },
        ]
    }

    /// The key a text event names, if it's a key change's.
    pub fn key_name(event: &Event) -> Option<&str> {
        match &event.body {
            Body::Text {
                kind: TextKind::Text,
                text,
            } => text.strip_prefix(KEY_PREFIX),
            _ => None,
        }
    }
}

/// A song's lyrics as MIDI: a lyric text event where each line starts,
/// an empty one where a gap (an instrumental, a breath) ends the line
/// before it; a line lasts until the next event, or the item's end. Old
/// Studio kept a line as an empty item labelled with its text on the
/// Keyflow folder's Lyrics track (`engine-domain/src/lyrics.rs:15`
/// `stamp_lines` at `6985ad98f`); an item here has no label, and a lyric
/// event is what a MIDI file says a sung line with.
pub mod lyrics {
    use super::*;

    /// A line starting at `at` ticks.
    pub fn line(at: i64, text: &str) -> Event {
        Event {
            at,
            body: Body::Text {
                kind: TextKind::Lyric,
                text: text.into(),
            },
        }
    }

    /// The end of the line before, at `at` ticks, with no line after it.
    pub fn gap(at: i64) -> Event {
        line(at, "")
    }

    /// The lines `events` hold, `(start, end, text)` in ticks, in time
    /// order, the last held to `end`.
    pub fn lines<'a>(events: impl IntoIterator<Item = &'a Event>, end: i64) -> Vec<(i64, i64, String)> {
        let mut said: Vec<(i64, &str)> = events
            .into_iter()
            .filter_map(|event| match &event.body {
                Body::Text {
                    kind: TextKind::Lyric,
                    text,
                } => Some((event.at, text.as_str())),
                _ => None,
            })
            .collect();
        said.sort_by_key(|(at, _)| *at);
        said.iter()
            .enumerate()
            .filter(|(_, (_, text))| !text.is_empty())
            .map(|(k, (at, text))| (*at, said.get(k + 1).map_or(end, |next| next.0), (*text).to_string()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cue_has_its_old_note_and_name() {
        assert_eq!(Cue::Verse.note(), 84);
        assert_eq!(Cue::PreChorus.note(), 90);
        assert_eq!(Cue::Ending.note(), 95);
        assert_eq!(Cue::Turnaround.note(), 98);
        assert_eq!(Cue::Exhortation.note(), 102);
        for note in 84..=102 {
            assert_eq!(Cue::from_note(note).unwrap().note(), note);
            assert_eq!(Cue::named(Cue::from_note(note).unwrap().name()), Cue::from_note(note));
        }
        assert_eq!((Cue::from_note(83), Cue::from_note(103)), (None, None));
        assert_eq!(Cue::named("End"), Some(Cue::Ending));
        assert_eq!(Cue::named("Pre Chorus"), Some(Cue::PreChorus));
    }

    #[test]
    fn counts_are_one_to_eight() {
        assert_eq!(
            (count::note(1), count::note(8), count::note(0), count::note(9)),
            (Some(72), Some(79), None, None)
        );
        assert!((1..=8).all(|n| count::number(count::note(n).unwrap()) == Some(n)));
    }

    #[test]
    fn a_trigger_is_a_sixteenth_or_half_the_gap() {
        assert_eq!(trigger_length(0, None), 240);
        assert_eq!(trigger_length(0, Some(960)), 240);
        assert_eq!(trigger_length(0, Some(100)), 50);
        assert_eq!(trigger_length(0, Some(1)), 1);
    }

    #[test]
    fn a_role_reads_back_from_item_data() {
        let mut data = KindData::new();
        assert_eq!(Role::of(&data), None);
        for role in [Role::Click, Role::Count, Role::Guide, Role::Chart, Role::Lyrics] {
            role.write_into(&mut data);
            assert_eq!(Role::of(&data), Some(role));
        }
        let content = midi_item::MidiItem::new().write_into(&data);
        assert_eq!(
            Role::of(&content),
            Some(Role::Lyrics),
            "a MIDI item's content leaves its role alone"
        );
    }

    #[test]
    fn a_chart_is_chord_tones_and_text() {
        let major = chart::chord(3, &[4, 7], 0, 960).unwrap();
        assert_eq!(
            major.iter().map(|note| note.pitch).collect::<Vec<_>>(),
            [63, 67, 70],
            "Eb major from Eb4"
        );
        assert!(major.iter().all(|note| note.velocity == 85));
        assert_eq!(chart::chord(0, &[80], 0, 960), None);
        let [signature, name] = chart::key(0, -3, false, "Eb major");
        assert_eq!(signature.body, Body::Key { sharps: -3, minor: false });
        assert_eq!(chart::key_name(&name), Some("Eb major"));
        assert_eq!(chart::key_name(&chart::symbol(0, "Ebmaj7")), None);
        assert_eq!(
            chart::section(0, "VS").body,
            Body::Text {
                kind: TextKind::Marker,
                text: "VS".into()
            }
        );
    }

    #[test]
    fn lyrics_read_back_as_their_lines_and_gaps() {
        let events = [
            lyrics::line(0, "Amazing grace"),
            lyrics::line(960, "How sweet the sound"),
            lyrics::gap(1920),
            lyrics::line(3840, "That saved"),
        ];
        assert_eq!(
            lyrics::lines(&events, 4800),
            [
                (0, 960, "Amazing grace".into()),
                (960, 1920, "How sweet the sound".into()),
                (3840, 4800, "That saved".into())
            ]
        );
    }
}
