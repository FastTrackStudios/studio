//! Parallel containers (`<< ... >>`): joining multi-line containers,
//! splitting branches and merging their measures.

use super::line::is_chord;
use crate::text::chart::melody::Melody;
use crate::text::chart::notations::{BarlineStyle, RepeatMark};
use crate::text::chart::parser::ChartParser;
use crate::text::chart::parser::helpers::RepeatCount;
use crate::text::chart::types::{Measure, RhythmElement};
use crate::text::chord::ChordRhythm;
use crate::text::parsing::TextSpan;
use crate::text::sections::SectionType;
use crate::text::time::{MusicalDuration, TimeSignature, TimeSignatureExt};

impl<'a> ChartParser<'a> {
    pub(in crate::text::chart::parser) fn join_multiline_parallel_containers(lines: &[&str]) -> Vec<String> {
        let mut out = Vec::new();
        let mut current = String::new();
        let mut parallel_depth = 0usize;
        let mut let_block_depth = 0usize;

        for line in lines {
            let trimmed = line.trim();
            if parallel_depth == 0 && let_block_depth == 0 {
                current.clear();
            } else if !current.is_empty() {
                if let_block_depth > 0 {
                    current.push('\n');
                } else {
                    current.push(' ');
                }
            }
            current.push_str(trimmed);
            parallel_depth = parallel_depth_for_line(parallel_depth, trimmed);
            let_block_depth = let_block_depth_for_line(let_block_depth, trimmed);

            if parallel_depth == 0 && let_block_depth == 0 {
                out.push(std::mem::take(&mut current));
            }
        }

        if !current.trim().is_empty() {
            out.push(current);
        }

        out
    }

    pub(super) fn normalize_parallel_container_syntax(input: &str) -> String {
        let mut out = String::with_capacity(input.len());
        let mut chars = input.chars().peekable();
        let mut parallel_depth = 0usize;
        let mut in_cue = false;

        while let Some(ch) = chars.next() {
            in_cue ^= ch == '"';
            if ch == '<' && chars.peek() == Some(&'<') {
                chars.next();
                parallel_depth += 1;
                continue;
            }

            if ch == '>' && chars.peek() == Some(&'>') {
                chars.next();
                parallel_depth = parallel_depth.saturating_sub(1);
                continue;
            }

            if parallel_depth > 0 && ch == ';' && !in_cue {
                out.push(' ');
            } else {
                out.push(ch);
            }
        }

        out
    }

    pub(super) fn parse_parallel_chord_line(
        &mut self,
        line: &str,
        repeat_count: RepeatCount,
        section_type: &SectionType,
        section_measure_count: Option<usize>,
        line_byte_offset: usize,
        default_chord_length: Option<(ChordRhythm, MusicalDuration)>,
        default_melody_duration: Option<String>,
        default_melody_octave: Option<u8>,
    ) -> Result<Vec<Measure>, String> {
        let separated = Self::separate_parallel_blocks(&Self::normalize_repeats_around_blocks(line));
        let rewritten = separated != line;
        let line = separated.as_str();
        let trimmed_line = line.trim();
        if trimmed_line.starts_with("<<") && trimmed_line.ends_with(">>") && Self::top_level_blocks(trimmed_line) == 1 {
            let trim_left = line.len() - line.trim_start().len();
            let measures = self.parse_parallel_sequence(
                trimmed_line,
                section_type,
                line_byte_offset + trim_left,
                default_chord_length,
                default_melody_duration.clone(),
                default_melody_octave,
            )?;
            let meter = self.last_meter(&measures);
            return self.played_again(measures, repeat_count, meter, section_type, section_measure_count);
        }

        let measure_parts = Self::split_top_level_measures_spanned(line);
        let mut measures = Vec::new();
        let mut opening = None;

        for (part_offset, part) in measure_parts {
            let trimmed_full = part.as_str();
            let trim_left = trimmed_full.len() - trimmed_full.trim_start().len();
            let trimmed = trimmed_full.trim();
            if trimmed.is_empty() {
                continue;
            }
            // A repeat closed after a block, or after a barline: its last bar's.
            let (cell, closes) = Self::closed_after(trimmed);
            let ends_block = cell.is_empty() || (cell.starts_with("<<") && cell.ends_with(">>"));
            let (trimmed, closes) = if ends_block { (cell, closes) } else { (trimmed, None) };
            if trimmed.is_empty() {
                if let (Some(passes), Some(last)) = (closes, measures.last_mut()) {
                    Self::close_repeat_on(last, passes);
                }
                continue;
            }
            let measure_offset = line_byte_offset + part_offset + trim_left;
            let (bars_before, tempos_before) = (measures.len(), self.tempo_changes.len());
            let keys_before = self.key_changes.len();

            if trimmed.starts_with("<<") && trimmed.ends_with(">>") {
                let mut read = self.parse_parallel_sequence(
                    trimmed,
                    section_type,
                    measure_offset,
                    default_chord_length.clone(),
                    default_melody_duration.clone(),
                    default_melody_octave,
                )?;
                if let [block] = read.as_mut_slice() {
                    block.source_span = Some(TextSpan::with_location(measure_offset, trimmed.len(), 0, 0));
                }
                if let (Some(passes), Some(last)) = (closes, read.last_mut()) {
                    Self::close_repeat_on(last, passes);
                }
                self.add_cell(&mut measures, read, &mut opening);
            } else {
                // Handing a bar that still holds a block back to the line
                // parser would land here again, forever.
                if trimmed.contains("<<") && trimmed.contains(">>") {
                    return Err(format!(
                        "a `<< … >>` block is a bar of its own: separate it from \
                         `{}` with `|`",
                        trimmed
                    ));
                }
                // Read a bar at a time, a `%` here repeats the bar before it
                // in this line (the line parser's own `carried_measure` is
                // the bar before the line), and then the line goes on.
                let carried = self.carried_measure.clone();
                let bars_before = Self::last_bars(&self.carried_bars, &measures);
                let carried_bars = std::mem::replace(&mut self.carried_bars, bars_before);
                if let Some(previous) = measures.last() {
                    self.carried_measure = Some(previous.clone());
                }
                self.in_parallel_part = true;
                let in_cell = std::mem::replace(&mut self.in_cell, true);
                // Its chords share the bar, as between any two barlines (`| F G |`).
                let said = trimmed.split('"').step_by(2).flat_map(str::split_whitespace);
                let rest = |word: &str| {
                    word.strip_prefix('r')
                        .is_some_and(|by| by.starts_with(|c: char| c.is_ascii_digit()))
                };
                let chords = said
                    .filter(|word| rest(word) || (is_chord(word) && !word.starts_with('%') && !word.contains("..")))
                    .count();
                let shared = (chords > 1).then(|| format!("{trimmed} |"));
                let parsed = self.parse_chord_line_inner(
                    shared.as_deref().unwrap_or(trimmed),
                    section_type,
                    Some(1),
                    measure_offset,
                    default_chord_length.clone(),
                    default_melody_duration.clone(),
                    default_melody_octave,
                );
                self.carried_measure = carried;
                self.carried_bars = carried_bars;
                self.in_parallel_part = false;
                self.in_cell = in_cell;
                // Every bar the cell holds (`F % | << … >>`), without the
                // empty ones a line is filled up with.
                let mut read = parsed?;
                let holds = |bar: &Measure| {
                    let sounds = |element: &RhythmElement| match element {
                        RhythmElement::Chord(chord) => chord.full_symbol != "s",
                        RhythmElement::Rest(_) => true,
                        RhythmElement::Space(_) => false,
                    };
                    bar.simile_run.is_some()
                        || !bar.melodies.is_empty()
                        || !bar.staff_text.is_empty()
                        || bar.rhythm_elements.iter().any(sounds)
                };
                read.truncate(read.iter().rposition(holds).map_or(1, |last| last + 1));
                // (Two chords given a length each have lost their places.)
                if let [bar] = read.as_mut_slice() {
                    bar.source_span = Some(TextSpan::with_location(measure_offset, trimmed.len(), 0, 0));
                }
                self.add_cell(&mut measures, read, &mut opening);
            }
            // A tempo or a key written in this bar was placed as if the line began here.
            let into = i32::try_from(bars_before).unwrap_or(i32::MAX);
            for change in &mut self.tempo_changes[tempos_before..] {
                change.position.total_duration.measure += into;
            }
            for change in &mut self.key_changes[keys_before..] {
                change.position.total_duration.measure += into;
            }
        }

        self.open_line(&mut measures, opening);
        // Places in a line rewritten above are not places in the one written.
        if rewritten {
            for bar in &mut measures {
                bar.source_span = None;
            }
        }

        let meter = self.last_meter(&measures);
        self.played_again(measures, repeat_count, meter, section_type, section_measure_count)
    }

    /// The repeat signs between the blocks of `line` as the words the bars
    /// are read with ([`Self::normalize_repeat_barlines`]); those in a block
    /// are its own to read.
    fn normalize_repeats_around_blocks(line: &str) -> String {
        if !line.contains("|:") && !line.contains(":|") {
            return line.to_owned();
        }
        // Each block one character, while the rest is rewritten.
        const BLOCK: char = '\u{1}';
        let (mut around, mut blocks) = (String::new(), Vec::new());
        for (is_block, piece) in Self::top_level_pieces(line) {
            if is_block {
                around.push(BLOCK);
                blocks.push(piece);
            } else {
                around.push_str(piece);
            }
        }
        let mut blocks = blocks.into_iter();
        let mut out = String::with_capacity(line.len());
        for c in Self::normalize_repeat_barlines(&around).chars() {
            if c == BLOCK {
                out.push_str(blocks.next().unwrap_or_default());
            } else {
                out.push(c);
            }
        }
        out
    }

    /// Whether every block of `line`, repeat signs in it, is all of its bar
    /// but for the signs, endings and words around it.
    pub(super) fn blocks_are_bars(line: &str) -> bool {
        let line = Self::separate_parallel_blocks(&Self::normalize_repeats_around_blocks(line));
        Self::split_top_level_measures_spanned(&line).iter().all(|(_, bar)| {
            let (bar, _) = Self::closed_after(bar.trim());
            match Self::top_level_blocks(bar) {
                0 => true,
                1 => bar.starts_with("<<") && bar.ends_with(">>"),
                _ => false,
            }
        })
    }

    /// `cell` without the closed repeat it ends in, and how often that says it
    /// is played (`<< … >> @repeat-end:4`).
    fn closed_after(cell: &str) -> (&str, Option<&str>) {
        let last = cell.split_whitespace().next_back().unwrap_or_default();
        match last.strip_prefix("@repeat-end") {
            Some(passes) => (cell[..cell.len() - last.len()].trim_end(), Some(passes)),
            None => (cell, None),
        }
    }

    /// `line`'s blocks (true) and the text before, between and after them.
    fn top_level_pieces(line: &str) -> Vec<(bool, &str)> {
        let b = line.as_bytes();
        let mut pieces = Vec::new();
        let (mut depth, mut in_quote, mut start, mut i) = (0usize, false, 0usize, 0usize);
        while i < b.len() {
            match b[i] {
                b'"' => in_quote = !in_quote,
                b'<' if !in_quote && b.get(i + 1) == Some(&b'<') => {
                    if depth == 0 {
                        pieces.push((false, &line[start..i]));
                        start = i;
                    }
                    depth += 1;
                    i += 1;
                }
                b'>' if !in_quote && b.get(i + 1) == Some(&b'>') => {
                    depth = depth.saturating_sub(1);
                    i += 1;
                    if depth == 0 {
                        pieces.push((true, &line[start..=i]));
                        start = i + 1;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        pieces.push((false, &line[start..]));
        pieces
    }

    /// Top-level `<< … >>` blocks in `line` (quotes skipped).
    fn top_level_blocks(line: &str) -> usize {
        let b = line.as_bytes();
        let (mut depth, mut count, mut in_quote, mut i) = (0usize, 0usize, false, 0usize);
        while i < b.len() {
            match b[i] {
                b'"' => in_quote = !in_quote,
                b'<' if !in_quote && b.get(i + 1) == Some(&b'<') => {
                    if depth == 0 {
                        count += 1;
                    }
                    depth += 1;
                    i += 1;
                }
                b'>' if !in_quote && b.get(i + 1) == Some(&b'>') => {
                    depth = depth.saturating_sub(1);
                    i += 1;
                }
                _ => {}
            }
            i += 1;
        }
        count
    }

    /// The two natural ways to write blocks without bar lines, spelled the
    /// way the parser reads them: back-to-back blocks (`<< … >> << … >>`)
    /// are separate bars, and staff text written just before a block
    /// (`^"Band In" << … >>`) goes inside it, on its chord lane. Positions
    /// shift only where a rewrite happened; spans in those lines are
    /// approximate.
    pub(super) fn separate_parallel_blocks(line: &str) -> String {
        if Self::top_level_blocks(line) == 0 {
            return line.to_string();
        }
        let pieces = Self::top_level_pieces(line);
        // Nothing but quoted notes, page breaks and barlines: `^"Band In"`,
        // `"quiet" ^"Build"`, `\break \doubleBar`; a repeat's sign, an ending.
        let is_annotation = |t: &str| {
            let mut rest = t.trim();
            if rest.is_empty() {
                return false;
            }
            while !rest.is_empty() {
                let word = rest.split_whitespace().next().unwrap_or_default();
                if crate::text::breaks::parse_break(word).is_some()
                    || crate::text::barlines::parse_barline(word).is_some()
                    || word == "@repeat-start"
                    || Self::parse_volta_token(word).is_some()
                {
                    rest = rest[word.len()..].trim_start();
                    continue;
                }
                rest = rest.strip_prefix('^').unwrap_or(rest);
                let Some(body) = rest.strip_prefix('"') else {
                    return false;
                };
                let Some(end) = body.find('"') else {
                    return false;
                };
                rest = body[end + 1..].trim_start();
            }
            true
        };
        // Where the barlines of a text outside the blocks are.
        let barlines = |text: &str| -> Vec<usize> {
            let mut quoted = false;
            let bar = |c: char| {
                quoted ^= c == '"';
                c == '|' && !quoted
            };
            text.match_indices(bar).map(|(at, _)| at).collect()
        };
        let mut out = String::new();
        let mut changed = false;
        // What is left to write of the text after the last block.
        let mut between = pieces.first().map_or("", |(_, text)| *text);
        for (nth, pair) in pieces[1..].chunks(2).enumerate() {
            let [(_, block), (_, after)] = pair else {
                // A block not closed yet: as it is.
                out.push_str(between);
                between = pair[0].1;
                break;
            };
            let bar = barlines(between).last().map_or(0, |at| at + 1);
            let (earlier, opening) = between.split_at(bar);
            let opening = Some(opening.trim()).filter(|text| is_annotation(text));
            out.push_str(if opening.is_some() { earlier } else { between });
            if nth > 0 && (earlier.is_empty() || opening.is_none()) && (between.trim().is_empty() || opening.is_some()) {
                out.push_str(" | ");
                changed = true;
            }
            between = after;
            let Some(opening) = opening else {
                out.push_str(block);
                continue;
            };
            changed = true;
            let inner = block.trim_start_matches("<<").trim_start();
            out.push_str(&format!("<< {opening} {inner}"));
        }
        out.push_str(between);
        if !changed {
            // Untouched lines keep their exact bytes, so spans stay exact.
            return line.to_string();
        }
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn parse_parallel_sequence(
        &mut self,
        container_text: &str,
        section_type: &SectionType,
        container_byte_offset: usize,
        default_chord_length: Option<(ChordRhythm, MusicalDuration)>,
        default_melody_duration: Option<String>,
        default_melody_octave: Option<u8>,
    ) -> Result<Vec<Measure>, String> {
        let inner_with_caps = container_text
            .strip_prefix("<<")
            .and_then(|s| s.strip_suffix(">>"))
            .ok_or_else(|| format!("Invalid parallel container: {}", container_text))?;
        let inner = inner_with_caps.trim();
        let inner_lead = inner_with_caps.len() - inner_with_caps.trim_start().len();
        let inner_offset = container_byte_offset + 2 + inner_lead;

        let branches = Self::split_top_level_parallel_branches_spanned(inner);
        let meter_after = self.one_bar_meter_over_block(inner);
        let mut merged: Vec<Measure> = Vec::new();

        for (branch_offset, branch) in branches {
            let trim_left = branch.len() - branch.trim_start().len();
            let trimmed = branch.trim();
            if trimmed.is_empty() {
                continue;
            }
            let parsed = self.parse_chord_line_inner(
                trimmed,
                section_type,
                None,
                inner_offset + branch_offset + trim_left,
                default_chord_length.clone(),
                default_melody_duration.clone(),
                default_melody_octave,
            )?;
            // A lane of marks alone (`; dyn f`) is the block's first bar's.
            let parsed = match self.loose_marks.take() {
                Some(marks) if parsed.is_empty() => vec![marks],
                _ => parsed,
            };
            let parsed = self.split_long_melody_branch_measures(parsed);

            if merged.len() < parsed.len() {
                let time_sig = self.time_signature.unwrap_or(TimeSignature::common_time());
                merged.resize_with(parsed.len(), || Self::fresh_measure(time_sig));
            }
            for (idx, branch_measure) in parsed.into_iter().enumerate() {
                Self::merge_parallel_branch_measure(&mut merged[idx], branch_measure);
            }
        }

        if let Some(after) = meter_after {
            self.time_signature = after;
            // The lanes were read in the block's own meter: a pickup is drawn in the one after it.
            let after = after.map_or((4, 4), |meter| (meter.numerator as u8, meter.denominator as u8));
            for measure in merged.iter_mut().filter(|measure| measure.pickup.is_some()) {
                measure.pickup = Some(after);
            }
        }
        Ok(merged)
    }

    /// A meter opening a block of one bar is every lane's: it is put in
    /// force. Of a one-bar meter (`<< !T3/4 C ; m{ … } >>`), the meter to go
    /// back to after the block is returned.
    fn one_bar_meter_over_block(&mut self, inner: &str) -> Option<Option<TimeSignature>> {
        if inner.contains('|') {
            return None;
        }
        let meter = crate::edit::commit::lead(inner)
            .split_whitespace()
            .find(|word| word.trim_start_matches('!').starts_with('T'))?;
        let (numerator, denominator) = Self::parse_time_signature(meter.trim_start_matches(['!', 'T']))?;
        let before = self
            .time_signature
            .replace(TimeSignature::new(numerator.into(), denominator.into()));
        meter.starts_with('!').then_some(before)
    }

    fn merge_parallel_branch_measure(merged: &mut Measure, branch_measure: Measure) {
        merged.chords.extend(branch_measure.chords);
        merged.rhythm_elements.extend(branch_measure.rhythm_elements);
        merged.rhythm_slashes.extend(branch_measure.rhythm_slashes);
        merged.text_cues.extend(branch_measure.text_cues);
        merged.staff_text.extend(branch_measure.staff_text);
        merged.figured_bass.extend(branch_measure.figured_bass);
        merged.dynamics.extend(branch_measure.dynamics);
        merged.classical_dynamics.extend(branch_measure.classical_dynamics);
        merged.hairpins.extend(branch_measure.hairpins);
        merged.pace.extend(branch_measure.pace);
        merged.suspensions.extend(branch_measure.suspensions);
        chord_chart::chart::melody::add_voice(&mut merged.melodies, branch_measure.melodies);
        merged.repeat_count = merged.repeat_count.max(branch_measure.repeat_count);
        // The block is one bar: a repeat, an ending or a break written on one
        // of its lanes is the bar's.
        merged.volta_start = merged.volta_start.take().or(branch_measure.volta_start);
        merged.starts = merged.starts.or(branch_measure.starts);
        merged.pickup = merged.pickup.or(branch_measure.pickup);
        if branch_measure.end_barline != BarlineStyle::Normal {
            merged.end_barline = branch_measure.end_barline;
        }
        if branch_measure.start_repeat != RepeatMark::None {
            merged.start_repeat = branch_measure.start_repeat;
        }
        if branch_measure.end_repeat != RepeatMark::None {
            merged.end_repeat = branch_measure.end_repeat;
        }
        merged.time_signature = branch_measure.time_signature;
        if merged.source_span.is_none() {
            merged.source_span = branch_measure.source_span;
        }
    }

    pub(super) fn split_long_melody_branch_measures(&self, measures: Vec<Measure>) -> Vec<Measure> {
        if measures.len() != 1 {
            return measures;
        }

        let mut iter = measures.into_iter();
        let measure = iter.next().expect("one measure");
        if !measure.chords.is_empty()
            || !measure.rhythm_elements.is_empty()
            || !measure.figured_bass.is_empty()
            || !measure.staff_text.is_empty()
            || !measure.text_cues.is_empty()
            || measure.melodies.len() != 1
        {
            return vec![measure];
        }

        let time_sig = TimeSignature::new(measure.time_signature.0.into(), measure.time_signature.1.into());
        let beats_per_measure = f64::from(time_sig.numerator) * 4.0 / f64::from(time_sig.denominator);
        if beats_per_measure <= 0.0 {
            return vec![measure];
        }

        let mut measure = measure;
        let melody = measure.melodies.pop().expect("one melody");
        let closes = (measure.end_barline, measure.end_repeat, measure.repeat_count);
        let cue = melody.cue;
        let bar_of = |notes| Melody {
            cue,
            ..Melody::with_notes(notes)
        };
        let mut split: Vec<Measure> = Vec::new();
        // What the lane opens with is its first bar's.
        let mut current = Measure {
            melodies: Vec::new(),
            end_barline: BarlineStyle::Normal,
            end_repeat: RepeatMark::None,
            repeat_count: 1,
            ..measure
        };
        let mut current_notes = Vec::new();
        let mut current_beats = 0.0;

        for note in melody.notes {
            let note_beats = note.duration_beats();
            if !current_notes.is_empty() && current_beats + note_beats > beats_per_measure + 0.001 {
                current.melodies.push(bar_of(current_notes));
                split.push(current);
                current = Self::fresh_measure(time_sig);
                current_notes = Vec::new();
                current_beats = 0.0;
            }
            current_beats += note_beats;
            current_notes.push(note);

            if (current_beats - beats_per_measure).abs() < 0.001 {
                current.melodies.push(bar_of(current_notes));
                split.push(current);
                current = Self::fresh_measure(time_sig);
                current_notes = Vec::new();
                current_beats = 0.0;
            }
        }

        if !current_notes.is_empty() {
            current.melodies.push(bar_of(current_notes));
            split.push(current);
        }
        if let Some(last) = split.last_mut() {
            (last.end_barline, last.end_repeat, last.repeat_count) = closes;
        }

        split
    }

    /// Like `split_top_level_measures`, but also returns the byte offset of
    /// each emitted part within `input`. Splits on `|` only at parallel-depth
    /// 0 and brace-depth 0, identical to the un-spanned version.
    /// Whitespace is preserved in the returned slice (callers re-trim and
    /// account for the leading whitespace when computing absolute offsets).
    pub(super) fn split_top_level_measures_spanned(input: &str) -> Vec<(usize, String)> {
        let mut parts: Vec<(usize, String)> = Vec::new();
        let mut current = String::new();
        let mut current_start: usize = 0;
        let mut last_byte_consumed: usize = 0;
        let mut parallel_depth = 0usize;
        let mut brace_depth = 0usize;
        let bytes = input.as_bytes();
        let mut i = 0;

        while i < bytes.len() {
            let b = bytes[i];
            // Two-byte tokens `<<` / `>>` first.
            if b == b'<' && bytes.get(i + 1) == Some(&b'<') {
                parallel_depth += 1;
                if current.is_empty() {
                    current_start = i;
                }
                current.push('<');
                current.push('<');
                i += 2;
                last_byte_consumed = i;
                continue;
            }
            if b == b'>' && bytes.get(i + 1) == Some(&b'>') {
                parallel_depth = parallel_depth.saturating_sub(1);
                if current.is_empty() {
                    current_start = i;
                }
                current.push('>');
                current.push('>');
                i += 2;
                last_byte_consumed = i;
                continue;
            }

            match b {
                b'{' => brace_depth += 1,
                b'}' => brace_depth = brace_depth.saturating_sub(1),
                b'|' if parallel_depth == 0 && brace_depth == 0 => {
                    if !current.trim().is_empty() {
                        parts.push((current_start, std::mem::take(&mut current)));
                    } else {
                        current.clear();
                    }
                    i += 1;
                    last_byte_consumed = i;
                    continue;
                }
                _ => {}
            }

            // Push character (handle multi-byte by slicing original input).
            let ch_end = next_utf8_boundary(input, i);
            if current.is_empty() {
                current_start = i;
            }
            current.push_str(&input[i..ch_end]);
            i = ch_end;
            last_byte_consumed = i;
        }
        let _ = last_byte_consumed;

        if !current.trim().is_empty() {
            parts.push((current_start, current));
        }
        parts
    }

    /// Like `split_top_level_parallel_branches`, but with byte offsets.
    /// Splits on `;` at brace-depth 0.
    pub(in crate::text::chart::parser) fn split_top_level_parallel_branches_spanned(input: &str) -> Vec<(usize, String)> {
        let mut parts: Vec<(usize, String)> = Vec::new();
        let mut current = String::new();
        let mut current_start: usize = 0;
        let mut brace_depth = 0usize;
        let bytes = input.as_bytes();
        let mut i = 0;
        let mut in_cue = false;

        while i < bytes.len() {
            let b = bytes[i];
            in_cue ^= b == b'"';
            match b {
                b'{' => brace_depth += 1,
                b'}' => brace_depth = brace_depth.saturating_sub(1),
                b';' if brace_depth == 0 && !in_cue => {
                    if !current.trim().is_empty() {
                        parts.push((current_start, std::mem::take(&mut current)));
                    } else {
                        current.clear();
                    }
                    i += 1;
                    continue;
                }
                _ => {}
            }

            let ch_end = next_utf8_boundary(input, i);
            if current.is_empty() {
                current_start = i;
            }
            current.push_str(&input[i..ch_end]);
            i = ch_end;
        }

        if !current.trim().is_empty() {
            parts.push((current_start, current));
        }
        parts
    }
}

/// Find the byte index of the next UTF-8 char boundary at or after `start`.
/// `start` must already be a valid char boundary in `s`.
fn next_utf8_boundary(s: &str, start: usize) -> usize {
    let bytes = s.as_bytes();
    let mut end = start + 1;
    while end < bytes.len() && !s.is_char_boundary(end) {
        end += 1;
    }
    end
}

fn parallel_depth_for_line(mut depth: usize, line: &str) -> usize {
    let bytes = line.as_bytes();
    let mut brace_depth = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                brace_depth += 1;
                i += 1;
            }
            b'}' => {
                brace_depth = brace_depth.saturating_sub(1);
                i += 1;
            }
            b'<' if brace_depth == 0 && bytes.get(i + 1) == Some(&b'<') => {
                depth += 1;
                i += 2;
            }
            b'>' if brace_depth == 0 && bytes.get(i + 1) == Some(&b'>') => {
                depth = depth.saturating_sub(1);
                i += 2;
            }
            _ => i += 1,
        }
    }
    depth
}

fn let_block_depth_for_line(mut depth: usize, line: &str) -> usize {
    if depth == 0 {
        let Some(rest) = line.trim_start().strip_prefix("let ") else {
            return 0;
        };
        let Some((_, value)) = rest.split_once('=') else {
            return 0;
        };
        if !value.trim_start().starts_with('{') {
            return 0;
        }
    }

    let mut in_quote = false;
    let mut escaped = false;
    for c in line.chars() {
        if in_quote {
            escaped = c == '\\' && !escaped;
            if c == '"' && !escaped {
                in_quote = false;
            }
            if c != '\\' {
                escaped = false;
            }
            continue;
        }

        match c {
            '"' => in_quote = true,
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    depth
}
