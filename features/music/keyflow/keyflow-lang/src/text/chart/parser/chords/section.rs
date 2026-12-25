//! A section's content lines: directives, cues, melody blocks and the
//! chord lines they decorate, and the `parse_chord_line*` entry points.

use super::tokens::tokenize_with_spans;
use crate::text::chart::cues::TextCue;
use crate::text::chart::dynamics::DynamicMarking;
use crate::text::chart::melody::{Melody, MelodyNote};
use crate::text::chart::parser::ChartParser;
use crate::text::chart::types::Measure;
use crate::text::chord::ChordRhythm;
use crate::text::sections::SectionType;
use crate::text::time::{MusicalDuration, TimeSignature, TimeSignatureExt};
use chord_chart::chart::{Dynamic, Hairpin, Pace, StaffText};

impl<'a> ChartParser<'a> {
    /// Parse section content lines into measures
    pub(in crate::text::chart::parser) fn parse_section_measures(
        &mut self,
        lines: &[&str],
        section_type: &SectionType,
        section_measure_count: Option<usize>,
    ) -> Result<Vec<Measure>, String> {
        self.loose_marks = None;
        let mut measures: Vec<Measure> = Vec::new();
        let mut pending_cues: Vec<TextCue> = Vec::new();
        let mut pending_dynamics: Vec<DynamicMarking> = Vec::new();
        let mut pending_classical_dynamics: Vec<Dynamic> = Vec::new();
        let mut pending_hairpins: Vec<Hairpin> = Vec::new();
        let mut pending_pace: Vec<Pace> = Vec::new();
        let mut pending_staff_text: Vec<StaffText> = Vec::new();

        // Seed each section from the chart-wide `\Duration` default (if any).
        // A `\Duration` inside the section overrides these below.
        let mut section_chord_length: Option<(ChordRhythm, MusicalDuration)> = self
            .default_duration
            .as_ref()
            .and_then(|v| Self::parse_chord_length_value(v, self.time_signature.unwrap_or(TimeSignature::common_time())));
        let mut section_melody_duration: Option<String> = self.default_duration.clone();
        let mut section_melody_octave: Option<u8> = self.melody_octave_memory;
        let logical_lines = Self::join_multiline_parallel_containers(lines);

        for line in &logical_lines {
            let line = line.as_str();
            let trimmed = line.trim();

            if let Some((name, value)) = Self::parse_alias_declaration(trimmed) {
                self.aliases.insert(name, value);
                continue;
            }

            if let Some(value) = trimmed.strip_prefix("\\duration ").or_else(|| trimmed.strip_prefix("\\Duration ")) {
                let value = value.trim();
                section_chord_length = Self::parse_chord_length_value(value, self.time_signature.unwrap_or(TimeSignature::common_time()));
                section_melody_duration = Some(value.to_string());
                continue;
            }

            if let Some(value) = trimmed.strip_prefix("\\octave ").or_else(|| trimmed.strip_prefix("\\Octave ")) {
                let value = value.trim();
                if let Some((octave, melody_block)) = value.split_once(char::is_whitespace)
                    && (melody_block.trim_start().starts_with("m{") || melody_block.trim_start().starts_with("m {"))
                {
                    let inline_octave = octave.parse::<u8>().ok().or(section_melody_octave);
                    match Melody::parse_block_with_defaults(melody_block.trim(), section_melody_duration.as_deref(), inline_octave) {
                        Ok((name, melody)) => {
                            if let Some(var_name) = name {
                                self.melody_variables.set(var_name, melody);
                            } else {
                                if let Some(octave) = Self::last_melody_context_octave(&melody) {
                                    section_melody_octave = Some(octave);
                                }
                                let time_sig = self.time_signature.unwrap_or(TimeSignature::common_time());
                                let mut measure = Self::fresh_measure(time_sig);
                                measure.melodies.push(melody);
                                let mut melody_measures = self.split_long_melody_branch_measures(vec![measure]);

                                if !pending_cues.is_empty() && !melody_measures.is_empty() {
                                    melody_measures[0].text_cues.append(&mut pending_cues);
                                }
                                if !pending_dynamics.is_empty() && !melody_measures.is_empty() {
                                    melody_measures[0].dynamics.append(&mut pending_dynamics);
                                }
                                if !pending_staff_text.is_empty() && !melody_measures.is_empty() {
                                    melody_measures[0].staff_text.append(&mut pending_staff_text);
                                }
                                if !pending_classical_dynamics.is_empty() && !melody_measures.is_empty() {
                                    melody_measures[0].classical_dynamics.append(&mut pending_classical_dynamics);
                                }
                                if !pending_hairpins.is_empty() && !melody_measures.is_empty() {
                                    melody_measures[0].hairpins.append(&mut pending_hairpins);
                                }
                                if let Some(first) = melody_measures.first_mut() {
                                    first.pace.append(&mut pending_pace);
                                }

                                self.tag_melody_line(line, &mut melody_measures);
                                measures.extend(melody_measures);
                            }
                        }
                        Err(e) => {
                            tracing::warn!("Failed to parse melody block '{}': {}", melody_block.trim(), e);
                        }
                    }
                    continue;
                }
                section_melody_octave = value.parse::<u8>().ok();
                continue;
            }

            if let Some(value) = trimmed.strip_prefix("\\ChordLength ") {
                section_chord_length =
                    Self::parse_chord_length_value(value.trim(), self.time_signature.unwrap_or(TimeSignature::common_time()));
                continue;
            }

            if let Some(staff_text) = self.parse_standalone_staff_text_line(trimmed) {
                pending_staff_text.extend(staff_text);
                continue;
            }

            if let Some(dynamic) = Self::parse_classical_dynamic_line(trimmed) {
                pending_classical_dynamics.push(dynamic);
                continue;
            }

            if let Some(hairpin) = Self::parse_hairpin_line(trimmed) {
                pending_hairpins.push(hairpin);
                continue;
            }

            if let Some(pace) = Pace::of_line(trimmed) {
                pending_pace.push(pace);
                continue;
            }

            // Check for melody variable definition (e.g., "mainRiff = m{ C_8 D_8 E_4 }")
            // (With other bars on the line it is one of them: a chord line's.)
            let alone = crate::text::chart::parser::bar_cells(trimmed).len() < 2;
            if trimmed.contains("= m{") || trimmed.contains("= m {") || alone && (trimmed.starts_with("m{") || trimmed.starts_with("m {")) {
                match Melody::parse_block_with_defaults(trimmed, section_melody_duration.as_deref(), section_melody_octave) {
                    Ok((name, melody)) => {
                        if let Some(var_name) = name {
                            // Store as a variable
                            self.melody_variables.set(var_name, melody);
                        } else {
                            if let Some(octave) = Self::last_melody_context_octave(&melody) {
                                section_melody_octave = Some(octave);
                            }
                            let time_sig = self.time_signature.unwrap_or(TimeSignature::common_time());
                            let mut measure = Self::fresh_measure(time_sig);
                            measure.melodies.push(melody);
                            let mut melody_measures = self.split_long_melody_branch_measures(vec![measure]);

                            if !pending_cues.is_empty() && !melody_measures.is_empty() {
                                melody_measures[0].text_cues.append(&mut pending_cues);
                            }
                            if !pending_dynamics.is_empty() && !melody_measures.is_empty() {
                                melody_measures[0].dynamics.append(&mut pending_dynamics);
                            }
                            if !pending_staff_text.is_empty() && !melody_measures.is_empty() {
                                melody_measures[0].staff_text.append(&mut pending_staff_text);
                            }
                            if !pending_classical_dynamics.is_empty() && !melody_measures.is_empty() {
                                melody_measures[0].classical_dynamics.append(&mut pending_classical_dynamics);
                            }
                            if !pending_hairpins.is_empty() && !melody_measures.is_empty() {
                                melody_measures[0].hairpins.append(&mut pending_hairpins);
                            }
                            if let Some(first) = melody_measures.first_mut() {
                                first.pace.append(&mut pending_pace);
                            }

                            self.tag_melody_line(line, &mut melody_measures);
                            measures.extend(melody_measures);
                        }
                    }
                    Err(e) => {
                        tracing::warn!("Failed to parse melody block '{}': {}", trimmed, e);
                    }
                }
                continue;
            }

            // Check if this is a text cue line
            // (one with chords after its words is read with them).
            if let Some(more) = only_cues(trimmed) {
                pending_cues.extend(more);
            } else if trimmed.starts_with('@') && trimmed.splitn(3, '"').nth(2).is_none_or(|after| after.trim().is_empty()) {
                // Parse text cue - always keep it pending for the next chord line
                match TextCue::parse(line) {
                    Ok(cue) => {
                        pending_cues.push(cue);
                    }
                    Err(e) => {
                        tracing::warn!("Failed to parse text cue '{}': {}", line, e);
                    }
                }
            } else if trimmed.starts_with('<')
                && !trimmed.starts_with("<<")
                && trimmed.contains('>')
                // With music after it, it is read with that.
                && (tokenize_with_spans(trimmed).len() == 1 || trimmed.find('>') == Some(trimmed.len() - 1))
                && !tokenize_with_spans(trimmed)
                    .first()
                    .and_then(|span| trimmed[span.as_range()].strip_prefix('<').and_then(|token| token.strip_suffix('>')))
                    .map(|name| self.aliases.contains_key(name))
                    .unwrap_or(false)
                && !self.expand_aliases_in_line(trimmed).trim_start().starts_with("<<")
            {
                // Check if this is a standalone dynamic marking line
                // Could be just "<Build>" or "<Build>:3" on its own line
                match DynamicMarking::parse(trimmed) {
                    Ok(dynamic) => {
                        pending_dynamics.push(dynamic);
                    }
                    Err(e) => {
                        tracing::warn!("Failed to parse dynamic marking '{}': {}", line, e);
                    }
                }
            } else {
                // Parse chords from line
                // Pass section measure_count for x^ calculation
                //
                // Positions computed inside the line parse (key changes) are
                // line-relative; publish the bars already written by earlier
                // lines of this section so they come out section-relative.
                self.section_bars_before = i32::try_from(measures.len()).unwrap_or(i32::MAX);
                self.carried_measure = measures.last().cloned();
                self.carried_bars = Self::last_bars(&[], &measures);
                // A `->140bpm` inside the line records the bar it falls in
                // counted from the line's start; shifted below to the
                // section's count, which is what a reader of the chart means.
                let tempo_changes_before = self.tempo_changes.len();
                self.skipped.clear();
                self.uneven_cells = false;
                let mut line_measures = self.parse_chord_line_with_default_chord_length(
                    line,
                    section_type,
                    section_measure_count,
                    section_chord_length.clone(),
                    section_melody_duration.clone(),
                    section_melody_octave,
                )?;

                if !self.skipped.is_empty() {
                    let words = std::mem::take(&mut self.skipped);
                    self.unread.push(super::super::super::Unread {
                        line: line.to_owned(),
                        words,
                    });
                }

                if let Some(mut marks) = self.loose_marks.take() {
                    pending_cues.append(&mut marks.text_cues);
                    pending_dynamics.append(&mut marks.dynamics);
                    pending_staff_text.append(&mut marks.staff_text);
                    pending_classical_dynamics.append(&mut marks.classical_dynamics);
                    pending_hairpins.append(&mut marks.hairpins);
                    pending_pace.append(&mut marks.pace);
                }

                // If we have pending cues, attach them to the first new measure
                if !pending_cues.is_empty() && !line_measures.is_empty() {
                    line_measures[0].text_cues.append(&mut pending_cues);
                }

                // If we have pending dynamics, attach them to the first new measure
                if !pending_dynamics.is_empty() && !line_measures.is_empty() {
                    line_measures[0].dynamics.append(&mut pending_dynamics);
                }
                if !pending_staff_text.is_empty() && !line_measures.is_empty() {
                    line_measures[0].staff_text.append(&mut pending_staff_text);
                }
                if !pending_classical_dynamics.is_empty() && !line_measures.is_empty() {
                    line_measures[0].classical_dynamics.append(&mut pending_classical_dynamics);
                }
                if !pending_hairpins.is_empty() && !line_measures.is_empty() {
                    line_measures[0].hairpins.append(&mut pending_hairpins);
                }
                if let Some(first) = line_measures.first_mut() {
                    first.pace.append(&mut pending_pace);
                }

                self.tag_line_spans(line, &mut line_measures);

                let line_base = i32::try_from(measures.len()).unwrap_or(i32::MAX);
                for change in &mut self.tempo_changes[tempo_changes_before..] {
                    change.position.total_duration.measure += line_base;
                }
                measures.extend(line_measures);
            }
        }

        // Marks no line of music came after are the last bar's; with no bar
        // at all (`"Drums only"`), the first of those the heading counts.
        let mut marks = Self::fresh_measure(self.time_signature.unwrap_or(TimeSignature::common_time()));
        marks.text_cues = pending_cues;
        marks.dynamics = pending_dynamics;
        marks.staff_text = pending_staff_text;
        marks.classical_dynamics = pending_classical_dynamics;
        marks.hairpins = pending_hairpins;
        marks.pace = pending_pace;
        match measures.last_mut() {
            Some(last) => Self::move_marks(&mut marks, last),
            None => self.loose_marks = Some(marks),
        }

        self.melody_octave_memory = section_melody_octave;
        self.section_bars_before = 0;
        self.carried_measure = None;
        self.carried_bars.clear();
        Ok(measures)
    }

    /// How many bars a token stands for by itself: a long rest's, or a
    /// sign's that repeats several.
    fn bars_of_token(token: &str) -> Option<usize> {
        crate::text::rests::parse_rest_run(token).or_else(|| Self::parse_bars_repeat(token).map(|(bars, times)| bars * times))
    }

    /// The bars read from `line` marked with it: each bar's provisional,
    /// line-relative span (line 0) gets the line's id in `line_texts`, for
    /// `assign_measure_source_spans` to place in the document.
    fn tag_line_spans(&mut self, line: &str, measures: &mut [Measure]) {
        // A barlined line: its bars are its cells, when they are as many.
        if line.contains('|') {
            // A long rest's cell (`"Drums" R1*4`) is the text of all its bars.
            // One with more in it (`C R1*4`) says no bar's own.
            let mut cells = Vec::new();
            // `x2` after them is no bar of its own.
            let written = Self::extract_repeat_syntax(line).0;
            let from = (written.as_ptr() as usize).saturating_sub(line.as_ptr() as usize);
            for (start, len) in crate::text::chart::parser::bar_cells(written) {
                let start = from + start;
                let cell = &line[start..start + len];
                let bars = match cell.split_whitespace().next_back().and_then(Self::bars_of_token) {
                    Some(_) if cell.split_whitespace().count() > 1 + crate::edit::commit::lead(cell).split_whitespace().count() => return,
                    Some(bars) => bars,
                    None => 1,
                };
                cells.resize(cells.len() + bars, (start, len));
            }
            // The bars past them play the line again (`x2`). When a cell held
            // more bars than one, which text is whose isn't said here.
            let copies = measures
                .iter()
                .skip(cells.len())
                .all(|m| m.source_span.is_none() && m.plays_back.is_some());
            if cells.len() <= measures.len() && copies && !self.uneven_cells {
                // `| A | B | x2`: the copies have no text of their own.
                for (i, m) in measures.iter_mut().enumerate() {
                    m.source_span = cells
                        .get(i)
                        .map(|&(start, len)| crate::text::parsing::TextSpan::with_location(start, len, 0, 0));
                }
            }
        }
        // A `<< chords ; m{ … } >>` block that is one bar: the line is its
        // text, as a melody line's is, so a section that replays this one
        // finds the bar it plays.
        // (A cue may be written before the block: `"Stop groove" << … >>`.)
        // (Or how often it is played after it: `<< … >> x2`.)
        let trimmed = Self::extract_repeat_syntax(line).0.trim();
        let mut block = trimmed;
        while let Some(rest) = block
            .strip_prefix("^\"")
            .or_else(|| block.strip_prefix("_\""))
            .or_else(|| block.strip_prefix('"'))
        {
            let Some(end) = rest.find('"') else { break };
            block = rest[end + 1..].trim_start();
        }
        if let [only, copies @ ..] = &mut *measures
            && only.source_span.is_none()
            && copies.iter().all(|copy| copy.plays_back.is_some())
            && block.starts_with("<<")
            && block.ends_with(">>")
        {
            let lead = line.len() - line.trim_start().len();
            only.source_span = Some(crate::text::parsing::TextSpan::with_location(lead, trimmed.len(), 0, 0));
        }
        if measures.iter().all(|m| m.source_span.is_none()) {
            return;
        }
        self.line_texts.push(line.to_owned());
        let id = u32::try_from(self.line_texts.len()).unwrap_or(u32::MAX);
        for m in measures.iter_mut() {
            if let Some(span) = m.source_span.as_mut() {
                span.line = 0;
                span.column = id;
            }
        }
    }

    /// A melody line (`m{ … }`) that is one bar: the line is its text.
    fn tag_melody_line(&mut self, line: &str, measures: &mut [Measure]) {
        if let [only] = measures {
            let lead = line.len() - line.trim_start().len();
            only.source_span = Some(crate::text::parsing::TextSpan::with_location(lead, line.trim().len(), 0, 0));
            self.tag_line_spans(line, measures);
        }
    }

    fn last_melody_context_octave(melody: &Melody) -> Option<u8> {
        melody
            .notes
            .iter()
            .rev()
            .find(|note| !note.is_rest() && !note.is_space())
            .and_then(Self::lowest_octave_in_note)
    }

    fn lowest_octave_in_note(note: &MelodyNote) -> Option<u8> {
        let mut lowest = note.octave;
        for (_, octave) in &note.extra_pitches {
            if let Some(octave) = octave {
                lowest = Some(lowest.map_or(*octave, |current| current.min(*octave)));
            }
        }
        lowest
    }

    /// Parse a line of chords into measures.
    ///
    /// Spans recorded for each chord token are byte-relative to `line` (with
    /// line/column = 0). When a parser is processing a sub-slice of a larger
    /// source line (parallel containers, repeats), use
    /// [`Self::parse_chord_line_with_offset`] to shift those spans into the
    /// original-line coordinate system.
    ///
    /// Test-only: production parses through
    /// `parse_chord_line_with_default_chord_length`. Kept as a convenience
    /// entry point for the parser unit tests.
    #[cfg(test)]
    pub(in crate::text::chart::parser) fn parse_chord_line(
        &mut self,
        line: &str,
        section_type: &SectionType,
        section_measure_count: Option<usize>,
    ) -> Result<Vec<Measure>, String> {
        self.parse_chord_line_with_offset(line, section_type, section_measure_count, 0)
    }

    pub(in crate::text::chart::parser) fn parse_chord_line_with_default_chord_length(
        &mut self,
        line: &str,
        section_type: &SectionType,
        section_measure_count: Option<usize>,
        default_chord_length: Option<(ChordRhythm, MusicalDuration)>,
        default_melody_duration: Option<String>,
        default_melody_octave: Option<u8>,
    ) -> Result<Vec<Measure>, String> {
        self.parse_chord_line_inner(
            line,
            section_type,
            section_measure_count,
            0,
            default_chord_length,
            default_melody_duration,
            default_melody_octave,
        )
    }

    /// Same as [`Self::parse_chord_line`] but shifts every emitted token span
    /// by `line_byte_offset` so spans line up with the surrounding source.
    ///
    /// Test-only: only reached via [`Self::parse_chord_line`].
    #[cfg(test)]
    #[allow(clippy::too_many_lines)]
    pub(in crate::text::chart::parser) fn parse_chord_line_with_offset(
        &mut self,
        line: &str,
        section_type: &SectionType,
        section_measure_count: Option<usize>,
        line_byte_offset: usize,
    ) -> Result<Vec<Measure>, String> {
        self.parse_chord_line_inner(line, section_type, section_measure_count, line_byte_offset, None, None, None)
    }
}

/// The cues of a line that is several of them and nothing else:
/// `@drums "Fill" @bass "Out"`.
fn only_cues(line: &str) -> Option<Vec<TextCue>> {
    let mut cues = Vec::new();
    let mut rest = line;
    while !rest.is_empty() {
        let open = rest.strip_prefix('@')?.find('"')? + 1;
        let close = open + 1 + rest[open + 1..].find('"')? + 1;
        cues.push(TextCue::parse(&rest[..close]).ok()?);
        rest = rest[close..].trim_start();
    }
    (cues.len() > 1).then_some(cues)
}
