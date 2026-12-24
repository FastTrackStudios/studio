//! Whether two readings of a chart hold the same music, wherever its text
//! stands: a key typed at the top of a chart moves every span after it and
//! changes no other bar. What a layout keeps from one reading to the next is
//! told by this.

use super::types::{ChartSection, ChordInstance, Measure, RhythmElement};
use crate::parsing::TextSpan;

fn all<T>(a: &[T], b: &[T], same: impl Fn(&T, &T) -> bool) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
}

impl ChordInstance {
    /// Whether `other` is this chord, wherever each is written.
    #[must_use]
    pub fn same_music(&self, other: &Self) -> bool {
        // Named one by one, so a field added is asked about here.
        let Self { root, full_symbol, parsed, rhythm, original_token, duration, position, push_pull, commands, source_span, display_override } = self;
        source_span.is_some() == other.source_span.is_some()
            && *full_symbol == other.full_symbol
            && *position == other.position
            && *duration == other.duration
            && *rhythm == other.rhythm
            && *push_pull == other.push_pull
            && *original_token == other.original_token
            && *display_override == other.display_override
            && *commands == other.commands
            && *root == other.root
            && *parsed == other.parsed
    }
}

impl Measure {
    /// Whether `other` is this bar, wherever each is written.
    #[must_use]
    pub fn same_music(&self, other: &Self) -> bool {
        let Self {
            chords,
            rhythm_elements,
            rhythm_slashes,
            time_signature,
            repeat_count,
            simile,
            rest_run,
            starts,
            text_cues,
            dynamics,
            classical_dynamics,
            hairpins,
            figured_bass,
            suspensions,
            staff_text,
            volta_start,
            end_barline,
            start_repeat,
            end_repeat,
            melodies,
            source_span: _,
            read_only,
            own_part: _,
            replays,
            plays_back,
            source_measure_number,
            source_measure_width,
        } = self;
        *time_signature == other.time_signature
            && all(chords, &other.chords, ChordInstance::same_music)
            && all(rhythm_elements, &other.rhythm_elements, |a, b| match (a, b) {
                (RhythmElement::Chord(a), RhythmElement::Chord(b)) => a.same_music(b),
                (a, b) => a == b,
            })
            && *rhythm_slashes == other.rhythm_slashes
            && *repeat_count == other.repeat_count
            && *simile == other.simile
            && *rest_run == other.rest_run
            && *starts == other.starts
            && *text_cues == other.text_cues
            && *dynamics == other.dynamics
            && *classical_dynamics == other.classical_dynamics
            && *hairpins == other.hairpins
            && *figured_bass == other.figured_bass
            && *suspensions == other.suspensions
            && *staff_text == other.staff_text
            && *volta_start == other.volta_start
            && *end_barline == other.end_barline
            && *start_repeat == other.start_repeat
            && *end_repeat == other.end_repeat
            && *melodies == other.melodies
            && *read_only == other.read_only
            && *replays == other.replays
            && *plays_back == other.plays_back
            && *source_measure_number == other.source_measure_number
            && *source_measure_width == other.source_measure_width
    }

    /// Where its chords are written, in order.
    pub fn chord_spans(&self) -> impl Iterator<Item = Option<TextSpan>> + '_ {
        let held = self.rhythm_elements.iter().filter_map(|element| if let RhythmElement::Chord(chord) = element { Some(chord) } else { None });
        self.chords.iter().chain(held).map(|chord| chord.source_span)
    }
}

impl ChartSection {
    /// Whether `other` is this section, wherever each is written.
    #[must_use]
    pub fn same_music(&self, other: &Self) -> bool {
        let Self { section, tracks, from_template, folded, source_span: _, template_span: _, alignment, implicit, clef } = self;
        *section == other.section
            && *from_template == other.from_template
            && *folded == other.folded
            && *implicit == other.implicit
            && *clef == other.clef
            && *alignment == other.alignment
            && all(tracks, &other.tracks, |a, b| {
                let super::track::Track { track_type, name, measures, melody, lyrics, color } = a;
                *track_type == b.track_type
                    && *name == b.name
                    && *color == b.color
                    && all(measures, &b.measures, Measure::same_music)
                    && *melody == b.melody
                    && *lyrics == b.lyrics
            })
    }
}
