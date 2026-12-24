//! Ties and slurs inside a bar, on rhythm slashes and on melody notes, and
//! the marks on melody notes. One that leaves the bar is left in the
//! bar's `open_arcs`, and its line draws it (`spanners`).

use crate::engraver::layout::context::LayoutContext;
use crate::engraver::layout::segment::SegmentType;
use crate::engraver::layout::tlayout::note::glyphs;
use crate::engraver::layout::tlayout::note_marks::GHOST_ROOM;
use crate::engraver::layout::tlayout::{
    ArticulationConfig, ArticulationContext, ArticulationInput, ArticulationType, SlurDirection, SlurEndpoint, SlurObstacle, SlurTieConfig,
    layout_articulation, layout_slur_with_obstacles, layout_tie,
};
use crate::engraver::notation::MeasureScene;
use crate::engraver::scene::node::SceneNode;
use crate::engraver::scene::paint::PaintCommand;

use super::ChartLayoutEngine;
use super::spanners::{OpenTie, SlurEnd};
use super::types::{MeasureMelodyData, melody_pitch_to_line_for_clef};

/// How wide Leland's fermata is, in spaces.
const FERMATA_WIDTH_SP: f64 = 2.488;
const FERMATA_ABOVE: char = '\u{E4C0}';
/// How wide a notehead is, in spaces.
const HEAD_WIDTH_SP: f64 = 1.18;

/// A ghost note's parentheses, one pair round each of its heads (`ys`),
/// their left edge at `x`.
fn parentheses(x: f64, ys: impl Iterator<Item = f64>, spatium: f64) -> Vec<PaintCommand> {
    let left = x - GHOST_ROOM * spatium;
    let right = x + (HEAD_WIDTH_SP + 0.2) * spatium;
    let glyph = |glyph, x, y| PaintCommand::glyph(glyph, kurbo::Point::new(x, y), spatium, peniko::Color::BLACK);
    ys.flat_map(|y| {
        [
            glyph(glyphs::NOTEHEAD_PARENTHESIS_LEFT, left, y),
            glyph(glyphs::NOTEHEAD_PARENTHESIS_RIGHT, right, y),
        ]
    })
    .collect()
}

impl ChartLayoutEngine {
    /// Add tie arcs on rhythm-slash heads marked `ChordRhythm::Slashes.tied`.
    ///
    /// For each slash chord whose data carries `tied = true`, drapes a tie
    /// arc from the right side of its last segment to the left side of the
    /// next segment. Mirrors MuseScore's `Tie` between rhythm-slash
    /// chord-rests.
    pub(super) fn add_slash_ties(
        &self,
        measure_result: &mut MeasureScene,
        measure: &crate::chart::types::Measure,
        ctx: &LayoutContext<'_>,
    ) {
        let spatium = ctx.spatium();
        let tie_config = SlurTieConfig::default();

        let chord_segments: Vec<_> = measure_result
            .segments
            .iter()
            .filter(|seg| seg.seg_type.contains(SegmentType::CHORD_REST))
            .collect();

        let staff_y = 2.0 * spatium;
        let ts = measure.time_signature;
        let per_beat = super::symbol_spacing::ticks_per_beat(ts);
        let time_sig = crate::time::TimeSignature::new(ts.0.into(), ts.1.into());

        for (chord_idx, chord) in measure.chords.iter().enumerate() {
            // `C // ~` and `G_4 ~` alike: a tie leaves the chord's last
            // attack, wherever the chord was written with slashes or a value.
            if !chord.rhythm.is_tied() {
                continue;
            }
            use crate::time::MusicalPositionExt as _;
            let onset = super::symbol_spacing::chord_onset_tick(measure, chord_idx, ts);
            let end_tick = onset + (chord.duration.to_beats(time_sig) * per_beat).round() as i32;
            let Some(last_seg_idx) = chord_segments.iter().rposition(|seg| seg.tick >= onset && seg.tick < end_tick) else {
                continue;
            };
            let from = chord_segments[last_seg_idx];
            let to = chord_segments.get(last_seg_idx + 1);
            // Segment positions and the measure width are in points.
            let start_x = from.x + spatium;
            let Some(to) = to else {
                measure_result.open_arcs.ties.push(OpenTie {
                    x: start_x,
                    y: staff_y - spatium,
                    below: true,
                    on_slash: true,
                });
                continue;
            };
            let end_x = to.x;
            let start = SlurEndpoint {
                x: start_x,
                y: staff_y - 1.0 * spatium,
                stem_up: false,
            };
            let end = SlurEndpoint {
                x: end_x,
                y: staff_y - 1.0 * spatium,
                stem_up: false,
            };
            let tie_layout = layout_tie(&start, &end, SlurDirection::Down, 3000 + last_seg_idx as u64, spatium, &tie_config);
            let mut node = SceneNode::anonymous_leaf(tie_layout.commands);
            node.set_element_type("chord_tie");
            measure_result.scene.add_child(node);
        }

        // A chord pushed inside the bar (`C // 'G //`) is struck on the
        // anticipation the rhythm builder carved for it and keeps sounding
        // through its written beat. Without a tie the slash on that beat
        // reads as a second attack, so tie the anticipation into it.
        for &(chord_idx, entry_idx) in &measure_result.internal_push_positions {
            let Some(chord) = measure.chords.get(chord_idx) else {
                continue;
            };
            if !chord.push_pull.as_ref().is_some_and(|(is_push, _)| *is_push) {
                continue; // staccato chords share the map; they don't sustain
            }
            // A push written with slashes (`C // 'G / F /`) keeps a slash on the
            // beat it was written on (the G sounds from the and of 2 through
            // beat 3): always tied. One written with a note value is all
            // anticipation when it lasts no longer than the carve (`'G_4 Am_4`:
            // the next note is Am's), so only a longer one ties.
            let slash_written = matches!(chord.rhythm, crate::chord::ChordRhythm::Slashes { .. });
            use crate::time::MusicalPositionExt as _;
            let chord_ticks = (chord.duration.to_beats(time_sig) * per_beat).round() as i32;
            if !slash_written && chord_ticks <= super::rhythm_builder::PUSH_CARVE_TICKS {
                continue;
            }
            let (Some(from), Some(to)) = (chord_segments.get(entry_idx), chord_segments.get(entry_idx + 1)) else {
                continue;
            };
            if to.tick <= from.tick {
                continue;
            }
            // From the tops of the heads, curving down between them: the
            // anticipation's stem and beam hang below the heads.
            let tie_y = staff_y - 1.0 * spatium;
            let start = SlurEndpoint {
                x: from.x + 0.9 * spatium,
                y: tie_y,
                stem_up: false,
            };
            let end = SlurEndpoint {
                x: to.x + 0.3 * spatium,
                y: tie_y,
                stem_up: false,
            };
            let tie_layout = layout_tie(&start, &end, SlurDirection::Down, 3500 + entry_idx as u64, spatium, &tie_config);
            let mut node = SceneNode::anonymous_leaf(tie_layout.commands);
            node.set_element_type("push_tie");
            measure_result.scene.add_child(node);
        }

        // A chord the next bar pushes back onto this one's last eighth is
        // held over the barline.
        for (seg_idx, _symbol) in &measure_result.spillback_positions {
            let Some(from) = chord_segments.get(*seg_idx) else {
                continue;
            };
            measure_result.open_arcs.ties.push(OpenTie {
                x: from.x + 0.9 * spatium,
                y: staff_y - spatium,
                below: true,
                on_slash: true,
            });
        }
    }

    /// Tie arcs on melody notes: a tie into the next note of the same bar
    /// ends at that note; one into the next bar (a note split at the
    /// barline, or written `~`) is left for the line to draw. The arc
    /// curves away from the stem. `across_barlines` turns those off for
    /// styles that print the second piece as a fresh attack. In a bar that
    /// voices share, `voice_above` says which side this one keeps to.
    pub(super) fn add_melody_ties(
        &self,
        measure_result: &mut MeasureScene,
        melody_data: &MeasureMelodyData,
        ctx: &LayoutContext<'_>,
        clef: crate::chart::ChartClef,
        across_barlines: bool,
        voice_above: Option<bool>,
    ) {
        let spatium = ctx.spatium();
        let tie_config = SlurTieConfig::default();

        let chord_segments: Vec<_> = measure_result
            .segments
            .iter()
            .filter(|seg| seg.seg_type.contains(SegmentType::CHORD_REST))
            .collect();

        let line_of = |i: usize| -> Option<i32> {
            let seg = melody_data.segments.get(i)?;
            let oct = seg.octave?;
            Some(melody_pitch_to_line_for_clef(&seg.pitch, oct, clef).0)
        };

        for (i, segment) in melody_data.segments.iter().enumerate() {
            if segment.is_rest {
                continue;
            }
            let line = line_of(i);
            let note_y = line.map_or(2.0 * spatium, |l| -(l as f64) * spatium / 2.0);
            // Away from the stem: the stem the note was actually drawn with
            // (a beam can turn a high note's stem up), and for a stemless
            // note the side its stem would take.
            let stem_up = measure_result
                .entry_stem_up
                .get(i)
                .copied()
                .flatten()
                .unwrap_or_else(|| line.is_some_and(|l| l < 0));
            // Tied to a note whose stem goes the other way: the tie curves
            // upward (Gould). Otherwise away from the shared stem side.
            let next_stem = measure_result.entry_stem_up.get(i + 1).copied().flatten();
            let next_in_bar = melody_data.segments.get(i + 1).is_some_and(|n| n.tie_from_previous);
            let mixed = segment.tie_to_next && next_stem.is_some_and(|n| n != stem_up);
            // A tie over the barline can't see the stem it runs to; both notes
            // are one pitch, so the pitch's own stem side decides (middle line and up: stem down, tie
            // above).
            let over_barline = segment.tie_to_next && !next_in_bar;
            let below = if let Some(above) = voice_above {
                !above
            } else if over_barline {
                line.is_some_and(|l| l < 0)
            } else {
                stem_up && !mixed
            };
            // A melody space draws as a rhythm slash, and a tie on it is a
            // slash tie: under the staff's middle, where `add_slash_ties`
            // draws the chord lane's. So a chord tied over the barline into
            // a space (`>F_8 ~` | `m{ ~s2 … }`) meets its other half and
            // reads as one tie, not two curving apart.
            let on_slash = segment.is_space()
                || (segment.tie_to_next && melody_data.segments.get(i + 1).is_some_and(|n| n.is_space() && n.tie_from_previous));
            let below = below || on_slash;
            let direction = if below { SlurDirection::Down } else { SlurDirection::Up };
            // A tie sits off the heads on its side (y grows downward), not
            // through their middles.
            let tie_y = if on_slash {
                2.0 * spatium
            } else {
                note_y + if below { 0.55 * spatium } else { -0.55 * spatium }
            };
            let Some(seg) = chord_segments.get(i) else {
                continue;
            };
            // Segment positions and the measure width are in points.
            let note_x = seg.x;

            if !segment.tie_to_next && segment.articulations.iter().any(|mark| mark == "let-ring") {
                // Left to ring: a short tie into nothing, short of the next note.
                let from = note_x + 1.1 * spatium;
                let room = chord_segments.get(i + 1).map_or(f64::INFINITY, |next| next.x - 0.1 * spatium);
                let to = (from + 2.2 * spatium).min(room).max(from + 0.8 * spatium);
                let [start, end] = [from, to].map(|x| SlurEndpoint {
                    x,
                    y: tie_y,
                    stem_up: false,
                });
                let tie_layout = layout_tie(&start, &end, direction, 1500 + i as u64, spatium, &tie_config);
                let mut node = SceneNode::anonymous_leaf(tie_layout.commands);
                node.set_element_type("let_ring");
                measure_result.scene.add_child(node);
            }
            if segment.tie_to_next {
                let next_in_bar = melody_data
                    .segments
                    .get(i + 1)
                    .filter(|n| n.tie_from_previous && !n.is_rest)
                    .and(chord_segments.get(i + 1));
                match next_in_bar {
                    Some(next) => {
                        let start = SlurEndpoint {
                            x: note_x + 1.1 * spatium,
                            y: tie_y,
                            stem_up: false,
                        };
                        let end = SlurEndpoint {
                            x: next.x - 0.1 * spatium,
                            y: tie_y,
                            stem_up: false,
                        };
                        let tie_layout = layout_tie(&start, &end, direction, 1000 + i as u64, spatium, &tie_config);
                        measure_result.scene.add_child(SceneNode::anonymous_leaf(tie_layout.commands));
                    }
                    None if across_barlines => measure_result.open_arcs.ties.push(OpenTie {
                        x: note_x + 1.1 * spatium,
                        y: tie_y,
                        below,
                        on_slash,
                    }),
                    None => {}
                }
            }
        }
    }

    /// Slurs on melody notes. A slur runs from its start note to its end
    /// note in the bar; one crossing a barline is left for the line to draw.
    /// It goes on the notehead side —
    /// below when every stem under it goes up, above otherwise (stems down,
    /// or mixed: Gould) — and arches over the notes inside it. One slur may
    /// hold others: an end closes the slur begun last, and the outer arches
    /// over the inner.
    pub(super) fn add_melody_slurs(
        &self,
        measure_result: &mut MeasureScene,
        melody_data: &MeasureMelodyData,
        ctx: &LayoutContext<'_>,
        clef: crate::chart::ChartClef,
    ) {
        let spatium = ctx.spatium();
        let config = SlurTieConfig::default();
        let segs = &melody_data.segments;
        let chord_segments: Vec<_> = measure_result
            .segments
            .iter()
            .filter(|seg| seg.seg_type.contains(SegmentType::CHORD_REST))
            .collect();
        // A note's heads, top and bottom: a slur on a chord meets its outer
        // note on the slur's side.
        let extent = |i: usize| -> Option<(f64, f64)> {
            let seg = segs.get(i)?;
            let oct = seg.octave?;
            let y_of = |pitch: &str, octave: u8| {
                let (line, _) = melody_pitch_to_line_for_clef(pitch, octave, clef);
                -(line as f64) * spatium / 2.0
            };
            let main = y_of(&seg.pitch, oct);
            Some(seg.extra_pitches.iter().fold((main, main), |(top, bottom), (p, o)| {
                let y = y_of(p, o.unwrap_or(oct));
                (top.min(y), bottom.max(y))
            }))
        };
        let xs: Vec<f64> = chord_segments.iter().map(|s| s.x).collect();
        let head_x = |i: usize| xs.get(i).map(|x| x + 0.6 * spatium);

        // (first, last, opens_before_bar, runs_past_bar) for each slur here.
        let mut spans: Vec<(usize, usize, bool, bool)> = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        for (i, seg) in segs.iter().enumerate() {
            if seg.is_rest {
                continue;
            }
            if seg.slur_stop {
                match open.pop() {
                    Some(start) => spans.push((start, i, false, false)),
                    None => spans.push((0, i, true, false)),
                }
            }
            if seg.slur_start {
                open.push(i);
            }
        }
        let last = segs.iter().rposition(|s| !s.is_rest);
        spans.extend(open.into_iter().map(|start| (start, last.unwrap_or(start), false, true)));

        let stems = measure_result.entry_stem_up.clone();
        let stem_of = |i: usize| stems.get(i).copied().flatten();
        const STEM: f64 = 3.5;
        // A note's ink for a slur passing on its `below` side, any stem
        // reaching that way with it.
        let note_ink = |i: usize, below: bool| -> Option<kurbo::Rect> {
            if segs.get(i)?.is_rest {
                return None;
            }
            let x = head_x(i)?;
            let (top, bottom) = extent(i)?;
            let reach = match stem_of(i) {
                Some(up) if up != below => STEM * spatium,
                _ => 0.5 * spatium,
            };
            let (y0, y1) = if below {
                (top - 0.5 * spatium, bottom + reach)
            } else {
                (top - reach, bottom + 0.5 * spatium)
            };
            Some(kurbo::Rect::new(x - 0.6 * spatium, y0, x + 0.6 * spatium, y1))
        };
        // The slurs drawn, inner before outer: their notes, side and ink.
        let mut drawn: Vec<(usize, usize, bool, kurbo::Rect)> = Vec::new();
        for (k, (a, b, from_start, to_end)) in spans.into_iter().enumerate() {
            let stems: Vec<bool> = (a..=b).filter_map(stem_of).collect();
            // Over a barline each half sees only its own bar's stems, and the
            // two halves must agree: such a slur goes above (Gould's choice
            // when the stems cannot settle it).
            let crosses = from_start || to_end;
            let below = !crosses && !stems.is_empty() && stems.iter().all(|up| *up);
            let side = if below { 1.0 } else { -1.0 };
            // Where the slur meets a note: off the head, or — when the stem
            // points into the slur's side — off the stem's tip.
            let attach = |i: usize| -> Option<(f64, f64)> {
                let (top, bottom) = extent(i)?;
                let (x, y) = (head_x(i)?, if below { bottom } else { top });
                // A flag or beam sits at the tip of a short note's stem.
                let short = segs.get(i).is_some_and(|s| s.beats < 1.0);
                let stem_into = match stem_of(i) {
                    Some(up) => up != below,
                    None => false,
                };
                // A staccato or tenuto on the slur's side sits inside it:
                // the slur clears the mark (marks go opposite the stem).
                let mark_inside = segs.get(i).is_some_and(|s| {
                    s.articulations
                        .iter()
                        .any(|a| matches!(a.as_str(), "staccato" | "staccatissimo" | "tenuto"))
                }) && stem_of(i).is_some_and(|up| up == below);
                let y = if mark_inside { y + side * 1.2 * spatium } else { y };
                Some(if stem_into {
                    // Stem on the slur's side: the stem stands at the head's
                    // right (up) or left (down) edge.
                    let sx = if below { x - 0.6 * spatium } else { x + 0.6 * spatium };
                    let clear = if short { 0.6 } else { 0.0 };
                    let flag_x = if short && !below { 0.4 * spatium } else { 0.0 };
                    (sx + flag_x, y + side * (STEM + 0.5 + clear) * spatium)
                } else {
                    (x, y + side * 0.9 * spatium)
                })
            };
            let (Some((xa, ya)), Some((xb, yb))) = (attach(a), attach(b)) else {
                continue;
            };
            // The notes it passes over, with any stem reaching its side.
            if crosses {
                // To the bar's end, or from its start: the line joins them.
                let end = |x, y, notes: std::ops::Range<usize>| {
                    let inner = drawn
                        .iter()
                        .filter(|(from, to, below, _)| !below && notes.start <= from + 1 && *to <= notes.end);
                    let inner: Vec<_> = inner.map(|(.., ink)| *ink).collect();
                    SlurEnd {
                        x,
                        y,
                        under: notes.filter_map(|i| note_ink(i, false)).chain(inner).collect(),
                    }
                };
                if from_start {
                    measure_result.open_arcs.slurs_in.push(end(xb, yb, 0..b));
                } else {
                    measure_result.open_arcs.slurs_out.push(end(xa, ya, a + 1..segs.len()));
                }
                continue;
            }
            let start = SlurEndpoint {
                x: xa,
                y: ya,
                stem_up: !below,
            };
            let end = SlurEndpoint {
                x: xb,
                y: yb,
                stem_up: !below,
            };
            let inner = drawn.iter().filter(|(from, to, side, _)| *side == below && a <= *from && *to <= b);
            let inner: Vec<_> = inner.map(|(.., ink)| *ink).collect();
            let obstacles: Vec<SlurObstacle> = (a + 1..b)
                .filter_map(|i| note_ink(i, below))
                .chain(inner)
                .map(SlurObstacle::note)
                .collect();
            let direction = if below { SlurDirection::Down } else { SlurDirection::Up };
            let layout = layout_slur_with_obstacles(&start, &end, direction, &obstacles, 3000 + k as u64, spatium, &config);
            drawn.push((a, b, below, layout.bbox));
            measure_result.scene.add_child(SceneNode::anonymous_leaf(layout.commands));
        }
        measure_result.open_arcs.notes = (0..segs.len()).filter_map(|i| note_ink(i, false)).collect();
    }

    /// Articulations on melody notes, opposite the stem (Gould): staccato,
    /// staccatissimo and tenuto close to the notehead — in the next space,
    /// off any staff line — accents and marcato outside the staff.
    pub(super) fn add_melody_articulations(
        &self,
        measure_result: &mut MeasureScene,
        melody_data: &MeasureMelodyData,
        ctx: &LayoutContext<'_>,
        clef: crate::chart::ChartClef,
    ) {
        let spatium = ctx.spatium();
        let config = ArticulationConfig::default();
        let chord_segments: Vec<_> = measure_result
            .segments
            .iter()
            .filter(|seg| seg.seg_type.contains(SegmentType::CHORD_REST))
            .collect();
        for (i, seg) in melody_data.segments.iter().enumerate() {
            if seg.articulations.is_empty() {
                continue;
            }
            let Some(cs) = chord_segments.get(i) else { continue };
            // Of all of them a rest is only ever held.
            if seg.is_rest {
                if seg.articulations.iter().any(|mark| mark == "fermata") {
                    let at = kurbo::Point::new(cs.x + (0.65 - FERMATA_WIDTH_SP / 2.0) * spatium, -2.8 * spatium);
                    let fermata = PaintCommand::glyph(FERMATA_ABOVE, at, spatium * config.scale, peniko::Color::BLACK);
                    measure_result.scene.add_child(SceneNode::anonymous_leaf(vec![fermata]));
                }
                continue;
            }
            let Some(oct) = seg.octave else { continue };
            let y_of = |pitch: &str, octave: u8| {
                let (line, _) = melody_pitch_to_line_for_clef(pitch, octave, clef);
                -(line as f64) * spatium / 2.0
            };
            let main = y_of(&seg.pitch, oct);
            let (top, bottom) = seg.extra_pitches.iter().fold((main, main), |(t, b), (p, o)| {
                let y = y_of(p, o.unwrap_or(oct));
                (t.min(y), b.max(y))
            });
            let x = cs.x + 0.65 * spatium;
            let stem_up = measure_result.entry_stem_up.get(i).copied().flatten().unwrap_or(main > 0.0);
            let above = !stem_up;
            for mark in &seg.articulations {
                let commands = match mark.as_str() {
                    "ghost" => {
                        let heads = std::iter::once(main).chain(seg.extra_pitches.iter().map(|(p, o)| y_of(p, o.unwrap_or(oct))));
                        parentheses(cs.x, heads, spatium)
                    }
                    _ => continue,
                };
                measure_result.scene.add_child(SceneNode::anonymous_leaf(commands));
            }
            // Stacked outward from the head, close marks first.
            let mut offset = 0.0;
            let mut names: Vec<&String> = seg.articulations.iter().collect();
            names.sort_by_key(|n| !matches!(n.as_str(), "staccato" | "staccatissimo" | "tenuto"));
            for (k, name) in names.into_iter().enumerate() {
                // A fall drops away from the notehead's right; a fermata
                // stands over the note, above the staff.
                if name == "fall" || name == "fermata" {
                    let (glyph, at) = if name == "fall" {
                        // brassFallSmoothShort
                        ('\u{E5DA}', kurbo::Point::new(x + 1.0 * spatium, main))
                    } else {
                        // fermataAbove, over the stem tip when the stem is up.
                        let reach = if stem_up { top - 3.5 * spatium } else { top };
                        (
                            FERMATA_ABOVE,
                            kurbo::Point::new(x - FERMATA_WIDTH_SP / 2.0 * spatium, reach.min(-2.0 * spatium) - 0.8 * spatium),
                        )
                    };
                    measure_result.scene.add_child(SceneNode::anonymous_leaf(vec![PaintCommand::glyph(
                        glyph,
                        at,
                        spatium * config.scale,
                        peniko::Color::BLACK,
                    )]));
                    continue;
                }
                let kind = match name.as_str() {
                    "staccato" => ArticulationType::Staccato,
                    "staccatissimo" => ArticulationType::Staccatissimo,
                    "tenuto" => ArticulationType::Tenuto,
                    "accent" => ArticulationType::Accent,
                    "marcato" => ArticulationType::Marcato,
                    _ => continue,
                };
                let close = matches!(
                    kind,
                    ArticulationType::Staccato | ArticulationType::Staccatissimo | ArticulationType::Tenuto
                );
                let id = 4000 + (i * 8 + k) as u64;
                if close && offset == 0.0 {
                    let glyph = if above {
                        kind.smufl_codepoint_above()
                    } else {
                        kind.smufl_codepoint_below()
                    };
                    let side = if above { -1.0 } else { 1.0 };
                    let mut y = (if above { top } else { bottom }) + side * spatium;
                    // Inside the staff (lines at whole spaces from the middle)
                    // a mark on a line moves into the next space out.
                    let in_staff = y.abs() <= 2.0 * spatium + 0.01;
                    if in_staff && ((y / spatium) - (y / spatium).round()).abs() < 0.1 {
                        y += side * 0.5 * spatium;
                    }
                    offset = (y - if above { top } else { bottom }).abs() + 0.5 * spatium;
                    measure_result.scene.add_child(SceneNode::anonymous_leaf(vec![PaintCommand::glyph(
                        glyph,
                        kurbo::Point::new(x - kind.glyph_dimensions().0 / 2.0 * spatium * config.scale, y),
                        spatium * config.scale,
                        peniko::Color::BLACK,
                    )]));
                } else {
                    let context = ArticulationContext::new(x, main, -2.0 * spatium, 2.0 * spatium)
                        .with_stem(if stem_up { x + 0.6 * spatium } else { x - 0.6 * spatium }, stem_up)
                        .with_chord_bounds(
                            top - offset * f64::from(u8::from(above)),
                            bottom + offset * f64::from(u8::from(!above)),
                        );
                    let layout = layout_articulation(&ArticulationInput::new(kind).with_id(id), &context, spatium, &config);
                    measure_result.scene.add_child(SceneNode::anonymous_leaf(layout.commands));
                }
            }
        }
    }
}
