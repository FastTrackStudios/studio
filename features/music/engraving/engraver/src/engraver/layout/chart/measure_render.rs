//! Per-measure layout: builds a [`MeasureScene`] from a parsed
//! [`Measure`](crate::chart::types::Measure) + its surrounding
//! [`LayoutContext`]. Includes count-in measure rendering and the
//! rhythm-expansion helpers used by `auto_rhythm_slashes`.

use crate::engraver::fonts::Glyph;
use crate::engraver::layout::context::LayoutContext;
use crate::engraver::layout::tlayout::{ClefType, NoteHeadType, NoteMarks, StemDirection};
use crate::engraver::notation::{Duration, MeasureBuilder, MeasureScene, RhythmEntry};
use crate::engraver::scene::node::SceneNode;
use crate::engraver::scene::paint::PaintCommand;
use crate::engraver::scene::{ElementType, SemanticId};
use kurbo::Point;
use peniko::Color;
use tracing::debug;

use super::rhythm_builder::{self, NoteHeadOverride, RhythmBuildConfig, RhythmSource};
use super::{ChartLayoutEngine, MeasureLayoutParams};

impl ChartLayoutEngine {
    /// Layout a single measure, returning the full MeasureScene with segment positions.
    ///
    /// If `melody_data` is provided, it contains preprocessed melody segments that account
    /// for spillover across measure boundaries. Otherwise, falls back to the measure's
    /// raw melody data (legacy behavior, doesn't handle cross-measure melodies).
    ///
    /// If `spillbacks` is provided, it contains chords from the next measure that push
    /// back across the barline and need to be rendered in this measure.
    pub(super) fn layout_measure(&self, params: MeasureLayoutParams<'_>) -> MeasureScene {
        let MeasureLayoutParams {
            measure,
            melody_data,
            spillbacks,
            measure_width,
            include_clef,
            include_time_sig,
            time_signature,
            time_sig_color,
            clef,
            ctx,
            id_base,
            is_boundary,
            harmony_style,
            opening_room,
        } = params;
        // Check if this measure has melodies (from preprocessed data or raw measure)
        let has_melodies = melody_data.map_or_else(|| !measure.melodies.is_empty(), |data| data.has_content());

        // Calculate measure duration in ticks based on time signature
        // Quarter note = 480 ticks, so beat duration depends on denominator
        let beat_ticks = match time_signature.1 {
            2 => 960, // Half note beat
            4 => 480, // Quarter note beat
            8 => 240, // Eighth note beat
            _ => 480, // Default to quarter
        };
        let _measure_ticks = beat_ticks * time_signature.0 as i32;
        let _beats_per_measure = time_signature.0 as f64;

        // Check if the measure has explicit chord rhythms (Lily, Rest, Space notation)
        // Staccato chords also produce explicit-style rhythm (eighth hit + rests)
        // so they need to preserve the Note/Rest distinction in the entries.
        let has_staccato_chords = measure.chords.iter().any(|c| {
            c.commands
                .iter()
                .any(|cmd| matches!(cmd, crate::chart::commands::Command::Staccato))
        });
        let has_explicit_chord_rhythm = rhythm_builder::measure_has_explicit_chord_rhythm(measure) || has_staccato_chords;

        // Check if there are triplet spillbacks that need rhythmic processing
        let has_triplet_spillbacks =
            spillbacks.is_some_and(|spills| spills.iter().any(|s| s.push_base == crate::chord::PushPullBase::Triplet));

        // Check if there are internal triplet pushes (pushed chords within this measure
        // that DON'T spill back to the previous measure). A push at beat 0 spills back,
        // so we only count pushes that occur after beat 0.
        // push_pull is Option<(bool, PushPullAmount)> where .1.base is the timing base
        // NOTE: Skip "s" (space) placeholder chords added by post-processor - they don't
        // represent actual musical content and shouldn't affect beat position calculation.
        let has_internal_triplet_push = {
            let mut cumulative_beats = 0usize;
            let mut found_internal = false;
            for chord in &measure.chords {
                // Skip space placeholders - they're not real chords
                if chord.full_symbol == "s" {
                    continue;
                }
                let is_triplet_push = chord
                    .push_pull
                    .as_ref()
                    .is_some_and(|(_, amount)| amount.base == crate::chord::PushPullBase::Triplet);
                // Only count as internal if we've accumulated some beats (not at beat 0):
                // a pull is always in its own bar.
                let is_pull = matches!(chord.push_pull, Some((false, _)));
                if is_triplet_push && (cumulative_beats > 0 || is_pull) {
                    found_internal = true;
                    break;
                }
                // Add this chord's beat count
                let chord_beats = match &chord.rhythm {
                    crate::chord::ChordRhythm::Slashes { count, .. } => *count as usize,
                    _ => 1,
                };
                cumulative_beats += chord_beats;
            }
            found_internal
        };

        // Determine the rhythm source
        // PRIORITY ORDER:
        // 1. ExplicitRhythm - when measure has explicit notation (r8t, _8t, etc.), always use it
        //    even if there are triplet pushes (the explicit notation already encodes the rhythm)
        // 2. SlashNotation with triplet rhythm - when triplet pushes need to alter the rhythm
        // 3. MelodyData - when melody dictates the rhythm
        // 4. SlashNotation (default) - simple slash notation
        let needs_triplet_rhythm = (has_triplet_spillbacks || has_internal_triplet_push) && self.config.push_alters_rhythm;

        debug!(
            "[rhythm-source-select] has_spillbacks={} has_internal={} needs_triplet={} has_explicit={}",
            has_triplet_spillbacks, has_internal_triplet_push, needs_triplet_rhythm, has_explicit_chord_rhythm
        );

        // Written notes win over chord durations: `G_2 Am_4. F_8` with a
        // melody says where the symbols go, while the notes are what the
        // player reads. Drawing slashes would hide the notes.
        let has_written_notes = melody_data.is_some_and(|d| d.segments.iter().any(|seg| !seg.is_rest));
        let source = if has_written_notes {
            RhythmSource::MelodyData(melody_data.expect("checked above"))
        } else if has_explicit_chord_rhythm {
            // Explicit rhythm takes priority - it already encodes the full rhythm including rests
            RhythmSource::ExplicitRhythm {
                elements: &measure.rhythm_elements,
                spillbacks,
            }
        } else if needs_triplet_rhythm {
            // Use SlashNotation with triplet generation for measures without explicit rhythm
            RhythmSource::SlashNotation {
                chords: &measure.chords,
                spillbacks,
            }
        } else if let Some(data) = melody_data {
            RhythmSource::MelodyData(data)
        } else {
            RhythmSource::SlashNotation {
                chords: &measure.chords,
                spillbacks,
            }
        };

        let config = RhythmBuildConfig {
            time_signature,
            use_stems: self.config.use_stems,
            auto_rhythm_slashes: false, // Applied separately below for finer control
            push_alters_rhythm: self.config.push_alters_rhythm,
        };

        // Build rhythm using the unified pipeline
        let rhythm_result = rhythm_builder::build_rhythm(source, &config);

        // Convert head type overrides from NoteHeadOverride to NoteHeadType
        let head_type_overrides: Vec<Option<NoteHeadType>> = rhythm_result
            .head_type_overrides
            .iter()
            .map(|opt| {
                opt.map(|o| match o {
                    NoteHeadOverride::Default => NoteHeadType::Normal,
                    NoteHeadOverride::Slash => NoteHeadType::Slash,
                    NoteHeadOverride::Cross => NoteHeadType::X,
                })
            })
            .collect();

        // Capture spillback positions and note pitches from rhythm result
        let mut spillback_positions = rhythm_result.spillback_positions.clone();
        let spillback_onsets = rhythm_result.spillback_onsets();
        let note_pitches = rhythm_result.note_pitches.clone();
        let note_pitch_stacks = rhythm_result.note_pitch_stacks.clone();
        let beams = rhythm_result.beams.clone();
        let graces = rhythm_result.graces.clone();
        // Where pushed chords are drawn, before the entries are re-split
        // below (so the ticks hold whatever the segments become).
        let push_onsets = rhythm_result.internal_push_onsets();
        // When each entry starts, and the bar's end.
        let starts: Vec<i32> = std::iter::once(0)
            .chain(rhythm_result.entries.iter().scan(0, |tick, entry| {
                *tick += entry.duration().ticks();
                Some(*tick)
            }))
            .collect();

        // Convert RhythmBuildResult to the format expected by MeasureBuilder
        let (rhythm_entries, full_rhythm, _rhythm_ticks, mut tuplet_specs, mut internal_push_positions) =
            if has_explicit_chord_rhythm || melody_data.is_some() {
                // Use entries directly for explicit rhythms and melody data
                (
                    Some(rhythm_result.entries),
                    Vec::<Duration>::new(),
                    rhythm_result.total_ticks,
                    rhythm_result.tuplet_specs,
                    rhythm_result.internal_push_positions,
                )
            } else {
                // Convert entries to Duration vec for slash notation
                let rhythm: Vec<Duration> = rhythm_result.entries.iter().map(RhythmEntry::duration).collect();
                (
                    None,
                    rhythm,
                    rhythm_result.total_ticks,
                    rhythm_result.tuplet_specs,
                    rhythm_result.internal_push_positions,
                )
            };

        // Convert measure width from points to spatiums for justification
        let width_spatiums = measure_width / self.config.spatium;

        // A bar is drawn as a rhythm figure — stemmed, a held half as a
        // hollow half slash — only when its written values say it is one: a
        // rest, a tie, a value shorter than the beat, or an articulated or
        // held (`_N` with an accent, staccato or fermata) value. Anything
        // else, including `Fadd2_2 Dm_4`, is a groove bar and reads as beat
        // slashes; and chords written with `/` are beat slashes even inside
        // a figure, because writing slashes is the writer saying "groove".
        let written_rhythm =
            !has_melodies && self.config.use_stems && reads_as_rhythm_figure(measure, time_signature, !spillback_positions.is_empty());

        // Apply auto_rhythm_slashes: expand whole/half notes to quarter slashes
        // This makes master rhythm charts easier to read by showing consistent quarter slashes
        // instead of whole note diamonds for sustained chords
        let beat = rhythm_builder::simple_beat(time_signature);
        let auto_expanded = self.config.auto_rhythm_slashes && !has_melodies && !has_explicit_chord_rhythm;
        let full_rhythm = if auto_expanded {
            expand_to_beats(full_rhythm.into_iter().map(RhythmEntry::Note), beat)
                .iter()
                .map(RhythmEntry::duration)
                .collect()
        } else {
            full_rhythm
        };
        // Expand half/whole note entries to quarter slashes when auto_rhythm_slashes is enabled.
        // Rests are preserved as-is (expand_to_beats keeps them unchanged).
        // In a rhythm figure only the slash-written chords are spelled out
        // as beats, and `beat_slashes` marks them to draw stemless.
        let mut beat_slashes: Vec<bool> = Vec::new();
        let rhythm_entries = rhythm_entries.map(|entries| {
            if written_rhythm {
                let slash_onsets = slash_written_onsets(measure, time_signature);
                let (expanded, mask) = expand_slash_written_entries(entries, &slash_onsets, beat);
                beat_slashes = mask;
                expanded
            } else if self.config.auto_rhythm_slashes && !has_melodies {
                expand_to_beats(entries, beat)
            } else {
                entries
            }
        });

        // The segments the builder will lay out, as (start tick, length).
        let segments = super::symbol_spacing::segments_from_lengths(match &rhythm_entries {
            Some(entries) => entries.iter().map(|e| e.duration().ticks()).collect::<Vec<_>>(),
            None => full_rhythm.iter().map(Duration::ticks).collect(),
        });
        // An entry written out as beats has moved those after it along.
        let moved = |entry: usize| {
            let tick = starts.get(entry).copied().unwrap_or(i32::MAX);
            segments.iter().position(|(start, _)| *start >= tick).unwrap_or(segments.len())
        };
        for (at, _) in &mut spillback_positions {
            *at = moved(*at);
        }
        for (_, at) in &mut internal_push_positions {
            *at = moved(*at);
        }
        for spec in &mut tuplet_specs {
            (spec.start_idx, spec.end_idx) = (moved(spec.start_idx), moved(spec.end_idx));
        }

        // Each segment wide enough that every chord symbol clears the next
        // one while sitting on its own slash: the beats widen, the symbols
        // stay put.
        let symbol_spacing = super::symbol_spacing::SymbolSpacing::new(self.config.spatium, self.config.min_chord_symbol_gap);
        let symbols =
            super::symbol_spacing::printed_symbols(measure, harmony_style, time_signature, is_boundary, &push_onsets, &spillback_onsets);
        let mut chord_min_widths = super::symbol_spacing::symbol_segment_minimums(&segments, &symbols, symbol_spacing);
        // Equal beats, equal space — as far as the bar has room for it. The
        // room past the symbols' own minimums goes first to evening the
        // beats out, rather than to whichever beat the springs favour.
        let equalized = super::symbol_spacing::equalize_equal_beats(&segments, &chord_min_widths);
        let signs = opening_room
            + if include_time_sig {
                super::system_widths::meter_sign_width(time_signature, self.config.spatium)
            } else {
                0.0
            };
        let room = (measure_width - signs - self.config.spatium * 3.0 - chord_min_widths.iter().sum::<f64>()).max(0.0);
        let shortfall: f64 = equalized.iter().zip(&chord_min_widths).map(|(e, m)| e - m).sum();
        if shortfall > 0.0 {
            let share = (room / shortfall).min(1.0);
            for (m, e) in chord_min_widths.iter_mut().zip(&equalized) {
                *m += (e - *m) * share;
            }
        }
        // The last notehead needs room to render without crossing the barline.
        if let Some(last) = chord_min_widths.last_mut() {
            *last = last.max(self.config.spatium * 1.5);
        }
        // A note tied to the next one in the bar needs room for the arc:
        // two sixteenths set head to head leave a tie nobody can see.
        if has_written_notes && let Some(data) = melody_data {
            for (i, seg) in data.segments.iter().enumerate() {
                if seg.tie_to_next
                    && data.segments.get(i + 1).is_some_and(|n| n.tie_from_previous)
                    && let Some(w) = chord_min_widths.get_mut(i)
                {
                    *w = w.max(2.6 * self.config.spatium);
                }
            }
        }

        // A beat the lower voices divide (a triplet under a quarter) needs
        // room for each of their notes: they are placed inside it.
        if let Some(data) = melody_data {
            let mut onsets: Vec<i32> = Vec::new();
            for voice in data.voices.iter().filter(|_| has_written_notes).chain([&data.cues]) {
                let mut tick = 0;
                for seg in voice {
                    onsets.push(tick);
                    tick += seg.to_duration().ticks();
                }
            }
            for (i, &(start, len)) in segments.iter().enumerate() {
                let inside = onsets.iter().filter(|&&o| o > start && o < start + len).count();
                if inside > 0
                    && let Some(w) = chord_min_widths.get_mut(i)
                {
                    *w = w.max((inside as f64 + 1.0) * 2.6 * self.config.spatium);
                }
            }
        }

        // Build the measure based on whether we have explicit rhythm entries or not
        let mut builder = MeasureBuilder::new()
            .id_base(id_base)
            .justify_to(width_spatiums)
            .no_barlines() // Barlines handled by chart_layout
            .beam_grouping(self.config.beam_grouping)
            .segment_min_widths(chord_min_widths)
            .opening_room(opening_room);

        // Set the rhythm using either entries (for explicit rhythms) or rhythm (for slash fills)
        let opens_on_rest = rhythm_entries
            .as_ref()
            .is_some_and(|entries| matches!(entries.first(), Some(RhythmEntry::Rest(_))));
        if let Some(entries) = rhythm_entries {
            builder = builder.entries(entries);
        } else {
            builder = builder.rhythm(full_rhythm);
        }

        // Apply head type overrides for mixed melody/slash notation
        if !head_type_overrides.is_empty() {
            builder = builder.head_type_overrides(head_type_overrides);
        }

        // Apply per-note pitch information for melody rendering
        if !note_pitches.is_empty() {
            builder = builder.note_pitches(note_pitches);
        }
        if note_pitch_stacks.iter().any(|s| !s.is_empty()) {
            builder = builder.note_pitch_stacks(note_pitch_stacks);
        }
        if let Some(data) = melody_data.filter(|_| has_written_notes) {
            builder = builder.note_marks(marks_of(&data.segments));
        }
        builder = builder.beams(beams);

        // Use rhythmic (slash) notation when:
        // - We have explicit chord rhythms (these should render as slashes with stems)
        //   and no written notes to show instead
        // - We don't have melodies (pure slash notation)
        if (has_explicit_chord_rhythm && !has_written_notes) || !has_melodies {
            builder = builder.rhythmic();

            // Stemless behavior:
            // 1. When use_stems is false and no triplets - all stemless via builder.stemless()
            // 2. When auto_rhythm_slashes is true - use auto_stemless() which makes
            //    plain quarters stemless but keeps tuplet notes with stems
            // 3. Otherwise - use auto_stemless() for per-note computation
            let has_triplets = !tuplet_specs.is_empty();

            if !self.config.use_stems && !has_explicit_chord_rhythm && !has_triplets {
                // Pure stemless mode - no triplets, just make everything stemless
                builder = builder.stemless();
            } else if written_rhythm && !has_written_notes {
                // A rhythm figure: every written attack keeps its stem, so a
                // dotted quarter beside an eighth reads as the figure it is;
                // the slash-written beats stay plain stemless slashes.
                builder = builder.written_rhythm().beat_slashes(beat_slashes);
            } else if self.config.auto_rhythm_slashes && !has_melodies {
                // Auto-rhythm slashes mode - use per-note auto_stemless()
                // This makes plain quarters stemless but keeps triplet notes with stems
                builder = builder.auto_stemless();
            }
            // Otherwise, compute_auto_stemless() runs automatically in build()
        }

        if include_clef {
            builder = builder.clef(ClefType::Treble);
        }

        if include_time_sig {
            builder = builder.time_signature(time_signature.0, time_signature.1);
            if let Some(color) = time_sig_color {
                builder = builder.time_signature_color(color);
            }
        } else {
            builder = builder.time_signature_meta(crate::engraver::notation::TimeSignature::new(time_signature.0, time_signature.1));
        }

        // Apply tuplet specifications for triplet groups
        for spec in &tuplet_specs {
            builder = builder.tuplet_group(spec.start_idx, spec.end_idx, spec.ratio);
        }

        // Voices sharing the bar: voice 1's stems up and its rests raised,
        // so the lower voices have the space below.
        // Each with its voice (`voices[0]` is voice 2: 1 from 0).
        let lower_voices: Vec<(u8, &[super::MelodyNoteSegment])> = melody_data
            .map(|d| {
                d.voices
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| !v.is_empty())
                    .map(|(k, v)| (u8::try_from(k + 1).unwrap_or(u8::MAX), v.as_slice()))
                    .collect()
            })
            .unwrap_or_default();
        if has_written_notes && !lower_voices.is_empty() {
            builder = builder.stem_direction(StemDirection::Up).rest_line(4);
        }

        let altered = |seg: &super::MelodyNoteSegment| {
            let key = melody_data.map_or(0, |data| data.key_signature);
            !seg.is_rest
                && seg.octave.is_some_and(|octave| {
                    super::types::melody_pitch_to_line_for_clef_and_key(&seg.pitch, octave, clef, key).1
                        != crate::engraver::layout::tlayout::Accidental::None
                })
        };
        let lower_altered = lower_voices.iter().any(|(_, voice)| voice.first().is_some_and(altered));
        // The player's own rests make room for the cue notes over them.
        let cues = melody_data.map_or(&[][..], |data| &data.cues);
        if !cues.is_empty() && !has_written_notes {
            builder = builder.rest_line(-4);
        }
        if has_written_notes && let Some(data) = melody_data {
            builder = builder.left_rooms(super::grace::rooms(&graces, data, &lower_voices));
        }
        let mut result = builder.opens_altered(has_written_notes && lower_altered).build(ctx);

        if has_written_notes && let Some(data) = melody_data {
            self.add_lower_voices(&mut result, data, &lower_voices, &config, width_spatiums, id_base, ctx, clef);
        }
        if !cues.is_empty()
            && let Some(data) = melody_data
        {
            self.add_cue_notes(&mut result, data, &config, width_spatiums, id_base, ctx, clef);
        }

        // Set internal push positions for chord rendering
        result.internal_push_positions = internal_push_positions;
        // Set spillback positions for placing spillback chords at correct triplet positions
        result.spillback_positions = spillback_positions;

        // Add ties for cross-barline notes (configurable — lead-sheet styles
        // sometimes prefer the second piece to render as a fresh attack).
        if let Some(data) = melody_data {
            let above = (!lower_voices.is_empty()).then_some(true);
            self.add_melody_ties(&mut result, data, ctx, clef, self.config.draw_melody_barline_ties, above);
            self.add_melody_slurs(&mut result, data, ctx, clef);
            self.add_melody_articulations(&mut result, data, ctx, clef);
            super::grace::draw(&mut result, &graces, ctx.spatium());
        }

        // Rhythm-slash ties (chord-side, independent of melody ties).
        self.add_slash_ties(&mut result, measure, ctx);
        let opens_on_rest = if has_written_notes {
            melody_data.and_then(|d| d.segments.first()).is_some_and(|s| s.is_rest)
        } else {
            opens_on_rest
        };
        result.open_arcs.first_head = (!opens_on_rest)
            .then(|| super::chord_layout::get_chord_rest_positions(&result).first().copied())
            .flatten();

        // A simile bar swaps its ink for the mark, and keeps everything else.
        //
        // The segments, widths and tick positions come from the layout above
        // and stay exactly as they are, so the cursor still tracks through the
        // bar, playback still knows how long it is, and the system still
        // spaces it like the measure it is. Only what gets drawn changes —
        // which is the whole claim a simile makes.
        if measure.simile && self.config.draw_similes {
            result.scene = match measure.simile_run {
                Some(run) => several_bars_scene(run, measure_width, ctx, id_base),
                None => simile_scene(measure_width, ctx, id_base),
            };
            result.open_arcs = Default::default();
        }

        // Nor do a long rest's bars change but in what's drawn: its first bar
        // draws the whole of it, the others nothing (`rest_runs`).
        if let Some(run) = measure.rest_run {
            let from = super::chord_layout::get_chord_rest_positions(&result)
                .first()
                .copied()
                .unwrap_or(0.0);
            result.scene = super::rest_runs::scene(&result.scene, run, from, measure_width, ctx, id_base);
            result.open_arcs = Default::default();
        }

        result
    }

    /// Voices 2 to 4 drawn into `result`, voice 1's bar: each laid out
    /// on voice 1's positions (a beat where voice 1 has none placed
    /// between its neighbours), stems down, rests lowered.
    #[allow(clippy::too_many_arguments)]
    fn add_lower_voices(
        &self,
        result: &mut MeasureScene,
        data: &super::MeasureMelodyData,
        voices: &[(u8, &[super::MelodyNoteSegment])],
        config: &RhythmBuildConfig,
        width_spatiums: f64,
        id_base: u64,
        ctx: &LayoutContext,
        clef: crate::chart::ChartClef,
    ) {
        let positions = beat_positions(result);
        for (k, (voice_index, segments)) in voices.iter().enumerate() {
            let id_base = id_base + 100_000 * (k as u64 + 1);
            let over: Vec<_> = std::iter::once(data.segments.as_slice())
                .chain(voices[..k].iter().map(|(_, voice)| *voice))
                .collect();
            let others: Vec<Vec<_>> = over
                .iter()
                .copied()
                .chain(voices[k + 1..].iter().map(|(_, voice)| *voice))
                .map(<[_]>::to_vec)
                .collect();
            let voice = one_voice(data, segments, others);
            let rhythm = rhythm_builder::build_rhythm(RhythmSource::MelodyData(&voice), config);
            let signed = rhythm_builder::signed(&rhythm);
            let mut positions = positions.clone();
            for (tick, by) in super::two_voices::aside(&over, segments, &signed, clef, data.key_signature) {
                for (_, x) in positions.iter_mut().filter(|(at, _)| (at - tick).abs() <= 1) {
                    *x += by * ctx.spatium();
                }
            }
            let mut built = self.voice_scene(
                &positions,
                &voice,
                rhythm,
                StemDirection::Down,
                config,
                width_spatiums,
                id_base,
                ctx,
                clef,
            );
            result.open_arcs.ties.append(&mut built.open_arcs.ties);
            // Its notes and rests are this voice's: a selection draws them
            // in its colour.
            built.scene.set_voice(*voice_index);
            result.scene.add_child(built.scene);
        }
    }

    /// The bar's cue notes drawn into `result`, small, stems up, on the
    /// beats what it has already stands on.
    #[allow(clippy::too_many_arguments)]
    fn add_cue_notes(
        &self,
        result: &mut MeasureScene,
        data: &super::MeasureMelodyData,
        config: &RhythmBuildConfig,
        width_spatiums: f64,
        id_base: u64,
        ctx: &LayoutContext,
        clef: crate::chart::ChartClef,
    ) {
        let positions = beat_positions(result);
        let cues: Vec<_> = data.cues.iter().map(super::grace::without).collect();
        let voice = one_voice(data, &cues, Vec::new());
        let rhythm = rhythm_builder::build_rhythm(RhythmSource::MelodyData(&voice), config);
        let mut built = self.voice_scene(
            &positions,
            &voice,
            rhythm,
            StemDirection::Up,
            config,
            width_spatiums,
            id_base + 400_000,
            ctx,
            clef,
        );
        super::cue_notes::shrink(&mut built.scene);
        result.scene.add_child(built.scene);
    }

    /// One voice of a bar by itself, on the places `positions` gives its beats.
    #[allow(clippy::too_many_arguments)]
    fn voice_scene(
        &self,
        positions: &[(i32, f64)],
        voice: &super::MeasureMelodyData,
        rhythm: rhythm_builder::RhythmBuildResult,
        stems: StemDirection,
        config: &RhythmBuildConfig,
        width_spatiums: f64,
        id_base: u64,
        ctx: &LayoutContext,
        clef: crate::chart::ChartClef,
    ) -> MeasureScene {
        let crosses = rhythm
            .head_type_overrides
            .iter()
            .map(|head| (*head == Some(NoteHeadOverride::Cross)).then_some(NoteHeadType::X))
            .collect();
        let mut builder = MeasureBuilder::new()
            .id_base(id_base)
            .justify_to(width_spatiums)
            .no_barlines()
            .beam_grouping(self.config.beam_grouping)
            .entries(rhythm.entries)
            .note_pitches(rhythm.note_pitches)
            .head_type_overrides(crosses)
            .note_marks(marks_of(&voice.segments))
            .stem_direction(stems)
            .rest_line(if stems == StemDirection::Down { -4 } else { 0 })
            .tick_x(positions.to_vec())
            .time_signature_meta(crate::engraver::notation::TimeSignature::new(
                config.time_signature.0,
                config.time_signature.1,
            ));
        if rhythm.note_pitch_stacks.iter().any(|s| !s.is_empty()) {
            builder = builder.note_pitch_stacks(rhythm.note_pitch_stacks);
        }
        builder = builder.beams(rhythm.beams);
        for spec in &rhythm.tuplet_specs {
            builder = builder.tuplet_group(spec.start_idx, spec.end_idx, spec.ratio);
        }
        let mut built = builder.build(ctx);
        let above = Some(stems == StemDirection::Up);
        self.add_melody_ties(&mut built, voice, ctx, clef, self.config.draw_melody_barline_ties, above);
        self.add_melody_slurs(&mut built, voice, ctx, clef);
        self.add_melody_articulations(&mut built, voice, ctx, clef);
        super::grace::draw(&mut built, &rhythm.graces, ctx.spatium());
        built
    }
}

/// `segments` as a bar of their own, sharing the staff with `others`.
fn one_voice(
    data: &super::MeasureMelodyData,
    segments: &[super::MelodyNoteSegment],
    others: Vec<Vec<super::MelodyNoteSegment>>,
) -> super::MeasureMelodyData {
    super::MeasureMelodyData {
        segments: segments.to_vec(),
        total_beats: segments.iter().map(|s| s.beats).sum(),
        clef: data.clef,
        key_signature: data.key_signature,
        voices: others,
        cues: Vec::new(),
    }
}

/// The marks each of `segments` makes room for, one for every segment.
fn marks_of(segments: &[super::MelodyNoteSegment]) -> Vec<NoteMarks> {
    segments.iter().map(|segment| NoteMarks::named(&segment.articulations)).collect()
}

/// Where a laid-out bar's beats stand (tick, x), and its end, so a beat
/// after its last note is placed before the barline.
fn beat_positions(result: &MeasureScene) -> Vec<(i32, f64)> {
    let beats = || result.segments.iter().filter(|s| s.seg_type.is_chord_rest());
    let end = beats()
        .last()
        .map(|last| (last.tick + last.ticks, result.width.max(last.x + last.width)));
    beats().map(|s| (s.tick, s.x)).chain(end).collect()
}

/// Each note of two beats or more as beat slashes (a bar's `beat`: a
/// quarter, an eighth in 7/8), what is left over as an eighth: sustained
/// chords read as rhythm slashes, the standard for master rhythm charts.
/// Rests stay as they are.
fn expand_to_beats(entries: impl IntoIterator<Item = RhythmEntry>, beat: Duration) -> Vec<RhythmEntry> {
    let beat_ticks = beat.ticks();
    let mut expanded = Vec::new();
    for entry in entries {
        match entry {
            RhythmEntry::Note(dur) if dur.ticks() >= beat_ticks * 2 => {
                expanded.extend((0..dur.ticks() / beat_ticks).map(|_| RhythmEntry::Note(beat)));
                if dur.ticks() % beat_ticks >= Duration::Eighth.ticks() {
                    expanded.push(RhythmEntry::Note(Duration::Eighth));
                }
            }
            other => expanded.push(other),
        }
    }
    expanded
}

/// The `repeat1Bar` mark, centred in the measure and sitting on the middle
/// staff line — one glyph where the slashes would have been.
///
/// SMuFL puts the glyph's origin on the middle line, which is where the
/// measure scene's own origin is, so the vertical placement is already right
/// and only the horizontal centring has to be worked out. The bounding box is
/// in staff spaces; a missing one (a font without the glyph) falls back to
/// centring on the advance the mark usually has, which is close enough that
/// the bar still reads.
fn simile_scene(measure_width: f64, ctx: &LayoutContext<'_>, id_base: u64) -> SceneNode {
    const FALLBACK_WIDTH_SPACES: f64 = 4.0;

    let spatium = ctx.spatium();
    let width_spaces = ctx.font.advance_width(Glyph::Repeat1Bar).map_or(FALLBACK_WIDTH_SPACES, |w| w.0);
    let x = (measure_width - width_spaces * spatium) / 2.0;

    let mut node = SceneNode::leaf(
        SemanticId::new(ElementType::Measure, id_base),
        vec![PaintCommand::Glyph {
            codepoint: Glyph::Repeat1Bar.codepoint(),
            position: Point::new(x.max(0.0), 0.0),
            size: spatium,
            color: Color::BLACK,
        }],
    );
    node.metadata.insert("simile".to_string(), "1".to_string());
    node
}

/// What a bar of a sign for several bars (`%%`) draws: the last bar before
/// its middle the sign, over the barline it ends at, and how many bars it
/// stands for above the staff; the others nothing.
fn several_bars_scene(run: crate::chart::RestRun, measure_width: f64, ctx: &LayoutContext<'_>, id_base: u64) -> SceneNode {
    let id = SemanticId::new(ElementType::Measure, id_base);
    if (run.index + 1) * 2 != run.bars {
        // Played as one, all the same: the cursor holds over the bar.
        let mut node = SceneNode::group(id);
        node.metadata.insert("simile".to_string(), run.bars.to_string());
        return node;
    }
    let spatium = ctx.spatium();
    let glyph = if run.bars == 2 { Glyph::Repeat2Bars } else { Glyph::Repeat4Bars };
    let width = ctx.font.advance_width(glyph).map_or(3.0, |w| w.0) * spatium;
    let size = spatium * 2.6;
    // The count in the meter's figures.
    let figure = if run.bars == 2 { "\u{e082}" } else { "\u{e084}" };
    let mut node = SceneNode::leaf(
        id,
        vec![
            PaintCommand::Glyph {
                codepoint: glyph.codepoint(),
                position: Point::new(measure_width - width / 2.0, 0.0),
                size: spatium,
                color: Color::BLACK,
            },
            PaintCommand::text(
                figure,
                "Leland",
                size,
                Point::new(measure_width - size * super::rest_runs::FIGURE_WIDTH / 2.0, -spatium * 3.2),
                Color::BLACK,
            ),
        ],
    );
    node.metadata.insert("simile".to_string(), run.bars.to_string());
    node
}

/// Whether a bar's written values make it a rhythm figure (see
/// `layout_measure`): a rest, or a `_N` value that is shorter than the
/// beat, tied, or articulated / held. `pushed_into`: the next bar's first
/// chord comes in before this one ends.
fn reads_as_rhythm_figure(measure: &crate::chart::types::Measure, time_signature: (u8, u8), pushed_into: bool) -> bool {
    use crate::chart::commands::Command;
    use crate::chart::types::RhythmElement;
    use crate::time::{MusicalPositionExt as _, TimeSignature};

    if !rhythm_builder::measure_has_explicit_chord_rhythm(measure) {
        return false;
    }
    let ts = TimeSignature::new(time_signature.0.into(), time_signature.1.into());
    // One written value filling the bar (`A_1`, `A_2.` in 3/4) is a hold:
    // the chord struck and let ring, drawn as the held slash it is. Pushed
    // into, it isn't held: its beats are counted to the push.
    let bar_beats = f64::from(time_signature.0);
    let mut chords = measure.rhythm_elements.iter().filter(|e| !matches!(e, RhythmElement::Space(_)));
    if let (Some(RhythmElement::Chord(only)), None) = (chords.next(), chords.next())
        && only.rhythm.has_lily_duration()
        && !only.rhythm.is_space()
        && !pushed_into
        && only.duration.to_beats(ts) >= bar_beats - 1e-6
    {
        return true;
    }
    measure.rhythm_elements.iter().any(|elem| match elem {
        RhythmElement::Rest(_) => true,
        RhythmElement::Space(_) => false,
        RhythmElement::Chord(chord) => {
            chord.rhythm.has_lily_duration()
                && !chord.rhythm.is_space()
                && (chord.duration.to_beats(ts) < 1.0 - 1e-6
                    || chord.rhythm.is_tied()
                    || chord
                        .commands
                        .iter()
                        .any(|c| matches!(c, Command::Accent | Command::AccentOnPush | Command::Staccato | Command::Fermata)))
        }
    })
}

/// Onset ticks of the chords (and continuation slashes) written with `/`
/// rather than a note value.
fn slash_written_onsets(measure: &crate::chart::types::Measure, time_signature: (u8, u8)) -> Vec<i32> {
    use crate::chart::types::RhythmElement;
    use crate::time::{MusicalPositionExt as _, TimeSignature};

    let ts = TimeSignature::new(time_signature.0.into(), time_signature.1.into());
    let per_beat = super::symbol_spacing::ticks_per_beat(time_signature);
    let mut beats = 0.0;
    let mut onsets = Vec::new();
    for elem in &measure.rhythm_elements {
        let (written_with_slashes, duration) = match elem {
            RhythmElement::Chord(c) => (!c.rhythm.has_lily_duration(), c.duration),
            RhythmElement::Space(s) => (true, s.duration),
            RhythmElement::Rest(r) => (false, r.duration),
        };
        if written_with_slashes {
            onsets.push((beats * per_beat).round() as i32);
        }
        beats += duration.to_beats(ts);
    }
    onsets
}

/// Spell the notes that start on a slash-written onset as `beat` slashes,
/// returning the entries and, per entry, whether it is such a beat slash.
fn expand_slash_written_entries(entries: Vec<RhythmEntry>, slash_onsets: &[i32], beat: Duration) -> (Vec<RhythmEntry>, Vec<bool>) {
    let beat_ticks = beat.ticks();
    let mut out = Vec::with_capacity(entries.len());
    let mut mask = Vec::with_capacity(entries.len());
    let mut tick = 0;
    for entry in entries {
        let len = entry.duration().ticks();
        match entry {
            RhythmEntry::Note(dur) if slash_onsets.contains(&tick) && len >= beat_ticks => {
                for _ in 0..len / beat_ticks {
                    out.push(RhythmEntry::Note(beat));
                    mask.push(true);
                }
                if len % beat_ticks >= Duration::Eighth.ticks() {
                    out.push(RhythmEntry::Note(Duration::Eighth));
                    mask.push(false);
                }
                let _ = dur;
            }
            other => {
                out.push(other);
                mask.push(false);
            }
        }
        tick += len;
    }
    (out, mask)
}
