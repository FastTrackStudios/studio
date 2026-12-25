//! Post-processing for parsed charts
//!
//! Handles section numbering, push/pull adjustments, and position calculation.

use super::ChartParser;
use crate::text::chart::types::{ChordInstance, Measure, RhythmElement};
use crate::text::chord::{ChordRhythm, PushPullAmount};
use crate::text::primitives::RootNotation;
use crate::text::sections::SectionNumberer;
use crate::text::time::{AbsolutePosition, MusicalDuration, MusicalPosition, MusicalPositionExt, TimeSignature};

// region:    --- Post Processing

impl<'a> ChartParser<'a> {
    /// Phase 3: Post-processing
    pub(super) fn post_process(&mut self) {
        // Auto-number sections using batch method for retroactive split letter assignment
        let mut numberer = SectionNumberer::new();
        let mut sections_to_number: Vec<crate::text::sections::Section> = self.sections.iter().map(|cs| cs.section.clone()).collect();

        numberer.number_sections(&mut sections_to_number);

        // Apply the numbering back to the chart sections
        for (i, section) in sections_to_number.iter().enumerate() {
            self.sections[i].section.number = section.number;
            self.sections[i].section.split_letter = section.split_letter;
            // An explicit label (`CH 2A`) is the badge, not a note under it.
            if chord_chart::sections::numbering::explicit_label(section.comment.as_deref()).is_some() {
                self.sections[i].section.comment = None;
            }
        }

        // Set ending key
        self.ending_key = self.current_key.clone();

        self.resolve_melody_octaves();

        // Calculate absolute positions for all elements BEFORE applying duration adjustments.
        // This ensures positions are based on original rhythm slots, not adjusted durations.
        // The position calculation handles push/pull by adjusting the sounding position
        // (e.g., a pushed chord sounds earlier than its written position).
        self.calculate_absolute_positions();

        // Apply push/pull timing adjustments to durations AFTER calculating positions.
        // This modifies how long each chord sounds (push: shorten current, lengthen previous)
        // but doesn't affect the calculated sounding positions.
        self.apply_push_pull_adjustments();

        // Generate rhythm slashes for empty beats in each measure
        self.generate_rhythm_slashes();

        // Compute chord-syllable alignments for sections with both chords and lyrics
        self.compute_alignments();

        // Note: Template recall is performed at *parse time*, not in post-processing:
        //   - Section-level recall: `parser/sections.rs` calls
        //     `self.templates.recall_transposed(&section_type, current_key)` when
        //     a section header is followed by empty content (and a prior
        //     same-type section has been stored as a template).
        //   - Melody-variable recall: `$name` tokens are expanded inline by
        //     `parser/chords.rs` via `self.melody_variables.get(name)`.
        // No post-processing pass is required.
    }

    fn resolve_melody_octaves(&mut self) {
        for section in &mut self.sections {
            for measure in section.measures_mut() {
                for melody in &mut measure.melodies {
                    melody.resolve_absolute_octaves();
                }
            }
        }
    }

    /// Compute chord-syllable alignments for sections that have both chord and lyrics tracks
    pub(super) fn compute_alignments(&mut self) {
        use crate::text::chart::chord_syllable_alignment::ChordSyllableAligner;
        use crate::text::chart::track::TrackType;

        for section in &mut self.sections {
            // Check if this section has both a chord track and a lyrics track
            let has_chords = section
                .tracks
                .iter()
                .any(|t| t.track_type == TrackType::Chords && !t.measures.is_empty());
            let has_lyrics = section
                .tracks
                .iter()
                .any(|t| t.track_type == TrackType::Lyrics && t.lyrics.as_ref().is_some_and(|l| !l.syllables.is_empty()));

            if !has_chords || !has_lyrics {
                continue;
            }

            // Collect all chords from the chord track
            let chords: Vec<_> = section
                .measures()
                .iter()
                .flat_map(|m| m.chords.iter())
                .filter(|c| c.full_symbol != "s") // Skip space placeholders
                .cloned()
                .collect();

            // Get lyrics from the lyrics track
            let syllables = section.lyrics_track().and_then(|t| t.lyrics.as_ref()).map(|l| &l.syllables);

            if let Some(syllables) = syllables
                && let Ok(alignment) = ChordSyllableAligner::align(&chords, syllables)
            {
                section.alignment = Some(alignment);
            }
        }
    }

    /// Apply push/pull timing adjustments
    /// A pushed or pulled chord is shortened by its amount, and the chord
    /// before it lengthened by as much: so a pulled chord comes in late, and
    /// the chord after either is where it is written.
    /// A push with no chord before it has a space (tacet) put there; a pull
    /// with none is only shortened.
    /// Works across measure boundaries
    pub(super) fn apply_push_pull_adjustments(&mut self) {
        use crate::text::chord::{Chord as ChordStruct, ChordQuality, LilySyntax};

        for section in &mut self.sections {
            // `duration`, in a bar of `meter`, `quarters` quarter notes longer.
            let longer = |duration: MusicalDuration, quarters: f64, meter: TimeSignature| {
                let by = quarters * f64::from(meter.denominator) / 4.0;
                MusicalDuration::from_beats((duration.to_beats(meter) + by).max(0.0), meter)
            };
            let meter_of = |measure: &Measure| TimeSignature::new(u32::from(measure.time_signature.0), u32::from(measure.time_signature.1));

            // We need to work with indices to insert new chords
            // First pass: identify chords that need space inserted
            let mut insertions: Vec<(usize, usize, ChordInstance)> = Vec::new(); // (measure_idx, chord_idx, space_chord)

            for (measure_idx, measure) in section.measures().iter().enumerate() {
                for (chord_idx, chord) in measure.chords.iter().enumerate() {
                    if let Some((is_push, _)) = chord.push_pull {
                        // Check if this is the first chord overall
                        let is_first = measure_idx == 0 && chord_idx == 0;

                        if is_push && is_first {
                            // Need to insert space before
                            // Initial space has 0 duration, will be filled by push adjustment
                            let space_duration = MusicalDuration::new(0, 0, 0); // DAW uses i32
                            let note = crate::text::primitives::MusicalNote::from_string("C").unwrap();
                            let root_notation = RootNotation::from_note_name(note);
                            let space_chord = ChordInstance::new(
                                root_notation.clone(),
                                "s".to_string(), // Space symbol
                                ChordStruct::new(root_notation, ChordQuality::Major),
                                ChordRhythm::space(LilySyntax::Whole, false, false, None),
                                "s".to_string(),
                                space_duration,
                                AbsolutePosition::at_beginning(),
                            );
                            insertions.push((measure_idx, chord_idx, space_chord));
                        }
                    }
                }
            }

            // Apply insertions (in reverse order to maintain indices)
            for (measure_idx, chord_idx, space_chord) in insertions.into_iter().rev() {
                section.measures_mut()[measure_idx].chords.insert(chord_idx, space_chord);
            }

            // A pushed chord written right after a rest or a space (in the
            // same bar, or at a bar's start after a bar ending in one) takes
            // its time from that rest: the chord before it already stopped.
            // A pulled one gives its time to it.
            // For each bar, its pushed and pulled chords in order: the rest or space
            // before each, as (bar, element), when there is one.
            let after_rest: Vec<Vec<Option<(usize, usize)>>> = {
                let measures = section.measures();
                measures
                    .iter()
                    .enumerate()
                    .map(|(m, measure)| {
                        measure
                            .rhythm_elements
                            .iter()
                            .enumerate()
                            .filter(|(_, e)| matches!(e, RhythmElement::Chord(c) if c.push_pull.is_some()))
                            .map(|(e, _)| {
                                let before = if e > 0 {
                                    Some((m, e - 1))
                                } else {
                                    m.checked_sub(1)
                                        .and_then(|p| measures[p].rhythm_elements.len().checked_sub(1).map(|last| (p, last)))
                                };
                                before.filter(|(bm, be)| {
                                    matches!(measures[*bm].rhythm_elements[*be], RhythmElement::Rest(_) | RhythmElement::Space(_))
                                })
                            })
                            .collect()
                    })
                    .collect()
            };
            // How much less each such rest lasts (below 0: more).
            let mut rests_shortened: Vec<((usize, usize), f64)> = Vec::new();

            // Second pass: flatten all chords and apply duration adjustments
            let mut all_chords: Vec<&mut ChordInstance> = Vec::new();
            // The meter of each one's bar, and which bar it is.
            let mut meters: Vec<TimeSignature> = Vec::new();
            let mut bars: Vec<usize> = Vec::new();
            // Each chord's rest before it, when it's a pushed or pulled chord after one.
            let mut rest_before: Vec<Option<(usize, usize)>> = Vec::new();
            for (m, measure) in section.measures_mut().iter_mut().enumerate() {
                let mut pushed = 0;
                let meter = meter_of(measure);
                for chord in &mut measure.chords {
                    meters.push(meter);
                    bars.push(m);
                    let is_moved = chord.push_pull.is_some() && chord.full_symbol != "s";
                    rest_before.push(if is_moved {
                        after_rest.get(m).and_then(|bar| bar.get(pushed)).copied().flatten()
                    } else {
                        None
                    });
                    if is_moved {
                        pushed += 1;
                    }
                    all_chords.push(chord);
                }
            }

            // Apply adjustments across all chords
            for i in 0..all_chords.len() {
                let Some((is_push, amount)) = all_chords[i].push_pull else {
                    continue;
                };
                let quarters = amount.to_beats();
                all_chords[i].duration = longer(all_chords[i].duration, -quarters, meters[i]);
                if let Some(rest) = rest_before[i] {
                    // After a rest: the rest gives the time (or takes it), the chord before keeps its own.
                    rests_shortened.push((rest, if is_push { quarters } else { -quarters }));
                } else if let Some(before) = i.checked_sub(1).filter(|before| bars[*before] + 1 >= bars[i]) {
                    // The chord before fills the time in. With none, a pulled one starts on silence;
                    // so does one after a bar of notes alone: the last chord ended bars ago.
                    all_chords[before].duration = longer(all_chords[before].duration, quarters, meters[before]);
                }
            }

            // Sync rhythm_elements with updated chord durations
            // We update the chord durations in rhythm_elements while preserving Space and Rest elements
            // Match by chord symbol since space insertions can shift indices —
            // and by occurrence, so the second `A/E` in `A/E_4. A/E_8` takes
            // the second chord's eighth, not the first one's dotted quarter.
            for measure in section.measures_mut() {
                let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
                for element in &mut measure.rhythm_elements {
                    if let RhythmElement::Chord(chord_el) = element {
                        let nth = seen.entry(chord_el.full_symbol.clone()).or_insert(0);
                        // Find the matching chord by symbol (skip spaces which have symbol "s")
                        if let Some(matching_chord) = measure.chords.iter().filter(|c| c.full_symbol == chord_el.full_symbol).nth(*nth) {
                            chord_el.duration = matching_chord.duration;
                        }
                        *nth += 1;
                    }
                }
            }

            // The rests that gave a push its time sound that much less, those that took a pull's more.
            for ((m, e), quarters) in rests_shortened {
                let measure = &mut section.measures_mut()[m];
                let meter = meter_of(measure);
                let duration = match &mut measure.rhythm_elements[e] {
                    RhythmElement::Rest(rest) => &mut rest.duration,
                    RhythmElement::Space(space) => &mut space.duration,
                    RhythmElement::Chord(_) => unreachable!("found as a rest or a space above"),
                };
                *duration = longer(*duration, -quarters, meter);
            }
        }
    }

    /// A push or pull's length in beats of `meter`: a note value, the same in
    /// every meter (`'` is an eighth, half a beat of 4/4 and one of 7/8).
    pub(super) fn push_pull_to_duration(amount: PushPullAmount, meter: TimeSignature) -> f64 {
        // `to_beats` counts quarter notes; it handles triplets and tuplets.
        amount.to_beats() * f64::from(meter.denominator) / 4.0
    }

    /// Where each chord, rest and space sounds: its bar, counted from the
    /// chart's first, and its beat there. Every bar starts on its own first
    /// beat, however full the one before it is written. A push at a bar's
    /// start sounds at the end of the bar before, counted in its own meter.
    pub(super) fn calculate_absolute_positions(&mut self) {
        use crate::text::chart::types::RhythmElement;

        let place = |bar: i32, beat: f64| {
            let beat = beat.max(0.0);
            let subdivision = ((beat % 1.0) * 1000.0).round() as i32;
            MusicalPosition::try_new(bar, beat.floor() as i32, subdivision.clamp(0, 999)).unwrap_or_else(|_| MusicalPosition::start())
        };
        let mut bar = 0;
        for (section_idx, section) in self.sections.iter_mut().enumerate() {
            for measure in section.measures_mut() {
                let meter = TimeSignature::new(u32::from(measure.time_signature.0), u32::from(measure.time_signature.1));
                let beats = f64::from(meter.numerator);
                let mut at = 0.0;
                for element in &mut measure.rhythm_elements {
                    let (position, duration, moved) = match element {
                        RhythmElement::Chord(chord) => {
                            let moved = chord.push_pull.map_or(0.0, |(is_push, amount)| {
                                let by = Self::push_pull_to_duration(amount, meter);
                                if is_push { -by } else { by }
                            });
                            (&mut chord.position, chord.duration, moved)
                        }
                        RhythmElement::Rest(rest) => (&mut rest.position, rest.duration, 0.0),
                        RhythmElement::Space(space) => (&mut space.position, space.duration, 0.0),
                    };
                    let sounds: f64 = at + moved;
                    let sounds = if sounds < 0.0 {
                        place((bar - 1).max(0), beats + sounds)
                    } else {
                        place(bar + (sounds / beats).floor() as i32, sounds % beats)
                    };
                    *position = AbsolutePosition::new(sounds, section_idx);
                    at += duration.to_beats(meter);
                }
                bar += 1;

                // Sync chords vec from rhythm_elements for backward compatibility
                measure.chords = measure
                    .rhythm_elements
                    .iter()
                    .filter_map(|el| match el {
                        RhythmElement::Chord(c) => Some(c.clone()),
                        _ => None,
                    })
                    .collect();
            }
        }

        // Update key changes with their actual positions
        // (They should be at the same position as the chord they precede)
        for _key_change in &mut self.key_changes {
            // Find the measure/chord where this key change occurs
            // For now, we'll keep the positions as they were set during parsing
            // In a more sophisticated implementation, we'd look up the exact position
        }
    }
}

// endregion: --- Post Processing
