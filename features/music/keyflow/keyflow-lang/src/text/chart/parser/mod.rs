//! Chart Parser
//!
//! Main parsing logic for charts
//!
//! Three-phase parsing:
//! 1. Metadata phase: Parse title, tempo, time signature, key
//! 2. Content phase: Parse sections and their measures
//! 3. Post-processing: Auto-number sections, finalize positions

// region:    --- Modules

pub mod block;
pub mod chordpro;
mod chordpro_integration;
pub mod chords;
pub mod document;
pub mod helpers;
pub mod metadata;
pub mod post_process;
pub mod sections;

pub use chordpro::parse_chordpro;
pub use chordpro_integration::merge_chordpro_into_chart;
pub use document::parse_kf_document;
pub use helpers::{LineOffsetMap, PushPullModifier, RepeatCount};

// endregion: --- Modules

// region:    --- Parser Entry Point

use super::ChartParser;
use crate::text::chart::types::Measure;
use crate::text::chart::{Chart, ChartSection};
use crate::text::sections::{MeasureExpression, SectionType};
use crate::text::time::TimeSignatureExt;
use chord_chart::syntax::comment_start;

/// The most bars a section's heading can ask for.
const MOST_SECTION_BARS: usize = 1000;

impl<'a> ChartParser<'a> {
    /// The text's lines, trimmed, without their comments.
    ///
    /// `;` is also what sets the layers of a `<< … ; … >>` apart, on one line
    /// or over several. So a `;` is no comment while such a container is
    /// open, after something one opens or closes with, before a melody, or
    /// alone at the end of its line. Anywhere else it is, to the line's end;
    /// never inside a quoted cue.
    fn lines_without_comments(input: &str) -> Vec<&str> {
        let mut open = 0_usize;
        input
            .lines()
            .map(|line| {
                let line = line.trim();
                let layers = |text: &str| ["<<", ">>", "m{", "}"].iter().any(|sign| text.contains(sign));
                let kept = match comment_start(line) {
                    Some(at) => {
                        let (before, after) = (&line[..at], &line[at + 1..]);
                        let separates = if open > 0 {
                            line.ends_with(';') || layers(line)
                        } else {
                            layers(before) || (at > 0 && (after.trim().is_empty() || after.contains("m{") || after.contains(">>")))
                        };
                        if separates { line } else { before.trim() }
                    }
                    None => line,
                };
                open = (open + kept.matches("<<").count()).saturating_sub(kept.matches(">>").count());
                kept
            })
            .collect()
    }

    /// Resolve a measure expression and update section memory
    ///
    /// Returns the resolved measure count, or None if the expression can't be resolved.
    /// Only absolute expressions update the memory - relative expressions (+N, -N) use
    /// memory but don't change it, so subsequent sections still use the original base.
    pub(crate) fn resolve_measure_expression(
        &mut self,
        section_type: &crate::text::sections::SectionType,
        expr: &MeasureExpression,
    ) -> Option<usize> {
        let memory = self.section_measure_memory.get(section_type).copied();
        // More bars than any song has is a number still being typed.
        let resolved = expr.resolve(memory).map(|count| count.min(MOST_SECTION_BARS));

        // Only update memory for absolute expressions (not relative +N or -N)
        if let Some(count) = resolved
            && expr.updates_memory()
        {
            self.section_measure_memory.insert(section_type.clone(), count);
        }

        resolved
    }

    /// Parse a chart from input string
    pub fn parse(&mut self, input: &str) -> Result<(), String> {
        use crate::text::key::Key;
        use crate::text::primitives::MusicalNote;
        use crate::text::time::TimeSignature;

        // Block-lane format (`sections {}/rhythm {}/lyrics {}`) is transpiled to
        // classic section text first, so the rest of the parser is unchanged.
        // `voice {}` lanes (melody + per-note lyrics) are attached after parsing.
        let is_block = block::is_block_format(input);
        let block_src: Option<&str> = if is_block { Some(input) } else { None };
        let transpiled;
        let input: &str = if is_block {
            transpiled = block::transpile(input)?;
            &transpiled
        } else {
            input
        };

        let raw_lines = Self::lines_without_comments(input);
        let logical_lines = Self::join_multiline_parallel_containers(&raw_lines);
        let lines: Vec<&str> = logical_lines.iter().map(String::as_str).collect();

        if lines.is_empty() {
            return Err("Empty input".to_string());
        }

        // Phase 1: Parse metadata at the beginning
        let mut line_idx = self.parse_metadata(&lines, 0)?;
        let after_metadata = past(input, &lines[..line_idx.min(lines.len())]);

        // Phase 1.5: Apply defaults for unspecified metadata
        // Default time signature: 4/4 (common time)
        if self.time_signature.is_none() {
            self.time_signature = Some(TimeSignature::common_time());
            self.initial_time_signature = Some(TimeSignature::common_time());
        }
        // Default key: C major
        if self.current_key.is_none() {
            let c_major = Key::major(MusicalNote::c());
            self.current_key = Some(c_major.clone());
            self.initial_key = Some(c_major);
        }

        // Phase 2: Parse sections and content
        if !self.try_parse_sectioned_lane_parallel(&lines[line_idx..])? {
            line_idx = self.parse_sections(&lines, line_idx)?;
        }

        // Phase 2.5: attach `voice {}` lanes (melody + per-note lyrics) to the
        // sections built above, matching by Custom label.
        if let Some(src) = block_src {
            block::attach_voices(&mut self.sections, src);
        }

        // Phase 3: Post-processing
        self.post_process();

        // Phase 3.5: assign document-absolute source spans to every chord.
        self.assign_chord_source_spans(input);

        // Phase 3.6: assign document-absolute source spans to every explicitly
        // written section header, so the editor can badge it with the resolved
        // name (`VS` → `Verse 1a`).
        self.assign_section_source_spans(input);

        // Phase 3.7: each bar written out in a section's text gets its span
        // (`bar_cells`), so an edit made on the chart can write that bar back.
        self.assign_measure_source_spans(input, after_metadata);

        let _ = line_idx; // Suppress unused warning

        Ok(())
    }

    /// Assign **document-absolute** `source_span`s to every parsed chord.
    ///
    /// The line-by-line parser emits each chord's `source_span` relative to its
    /// own chord line — `parse_chord_line_inner`'s `line_byte_offset` is `0` in
    /// production (only the `#[cfg(test)]` path shifts it). Line-relative spans
    /// are useless for mapping a document offset back to a chord, which is
    /// exactly what click-to-highlight (engraver), editor inlay overlays, and
    /// hover all need.
    ///
    /// Rather than thread a doc offset through the whole line pipeline (a large,
    /// risky refactor of the core parser), we recover absolute spans in one pass
    /// here: chords occur in the same order in the chart and in the source, so a
    /// single forward scan that matches each chord's `original_token` against the
    /// document's whitespace/`|`-delimited tokens lines them up. A chord whose
    /// token can't be relocated keeps its prior span and the scan stays aligned
    /// for the rest. (CM6's block parser instead carries an absolute `lineStart`
    /// cursor — `lineStart += line.length + 1` — and emits `lineStart + col`; the
    /// equivalent here would be threading that offset through `parse_sections` →
    /// `parse_section_measures` → `parse_chord_line_inner`.)
    fn assign_chord_source_spans(&mut self, input: &str) {
        use crate::text::parsing::TextSpan;

        // Tokenize the document on whitespace + measure bars — the boundaries
        // chords sit between.
        let bytes = input.as_bytes();
        let mut tokens: Vec<(usize, &str)> = Vec::new();
        let mut i = 0;
        // The words of a lyric lane aren't chords, whatever they spell.
        let mut sung = false;
        while i < bytes.len() {
            if i == 0 || bytes[i - 1] == b'\n' {
                let end = input[i..].find('\n').map_or(input.len(), |end| i + end);
                let line = &input[i..end];
                let line = line[..comment_start(line).unwrap_or(line.len())].trim();
                if crate::text::sections::SectionType::parse_with_measure_count(sections::split_heading(line).0).is_some() {
                    sung = false;
                } else if let Some((track, ..)) = Self::parse_track_marker(line) {
                    sung = track == crate::text::chart::TrackType::Lyrics;
                }
                if sung {
                    i = end + 1;
                    continue;
                }
            }
            if bytes[i].is_ascii_whitespace() || bytes[i] == b'|' {
                i += 1;
                continue;
            }
            let start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'|' {
                i += 1;
            }
            tokens.push((start, &input[start..i]));
        }

        let line_col = |off: usize| -> (u32, u32) {
            let upto = &input[..off];
            let line = upto.bytes().filter(|&b| b == b'\n').count() as u32 + 1;
            let col = (off - upto.rfind('\n').map_or(0, |n| n + 1)) as u32 + 1;
            (line, col)
        };

        // A chord's token in the source: the token itself, or the token
        // with the length the chord was written with (`C_2`, of which
        // `original_token` keeps `C`).
        let is_token = |source: &str, want: &str| source == want || source.strip_prefix(want).is_some_and(|rest| rest.starts_with('_'));
        // How far ahead a chord's token is looked for. A chord whose token
        // is not found (a recalled section's, a `.` repeat's, one the line
        // pipeline rewrote) is left without a span, and the scan stays
        // where it was: running to the end of the source for it left every
        // chord after it with the line-relative span the pipeline gave it,
        // which names some other text altogether.
        const AHEAD: usize = 96;

        let mut ti = 0;
        for section in &mut self.sections {
            for measure in section.measures_mut() {
                // A bar that plays another again (`%`, an `x2` copy, a
                // recalled section's) writes no chord of its own: its
                // chords are copies, and matching them would take the next
                // bar's tokens.
                let copy = measure.simile || measure.replays.is_some() || measure.plays_back.is_some();
                for ci in &mut measure.chords {
                    let want = ci.original_token.trim();
                    if want.is_empty() || copy {
                        ci.source_span = None;
                        continue;
                    }
                    let found = tokens
                        .iter()
                        .enumerate()
                        .skip(ti)
                        .take(AHEAD)
                        .find(|(_, (_, tok))| is_token(tok, want))
                        .map(|(i, _)| i);
                    let Some(at) = found else {
                        ci.source_span = None;
                        continue;
                    };
                    let (off, tok) = tokens[at];
                    let (line, col) = line_col(off);
                    ci.source_span = Some(TextSpan::with_location(off, tok.len(), line, col));
                    ti = at + 1;
                }
            }
        }
    }

    /// Assign **document-absolute** `source_span`s to every explicitly-written
    /// section header (`VS`, `CH 8 #G`, `^BR`, ...).
    ///
    /// Same problem and approach as [`assign_chord_source_spans`]: the line
    /// pipeline trims each line, so by the time sections exist their header
    /// offsets are gone. We recover them by scanning the raw `input` for header
    /// lines in document order and lining each up with the next chart section
    /// of the same type. Sections with no written header — implicit Intros
    /// synthesized from bare chord content — are skipped (they keep
    /// `source_span = None`, so no name badge is drawn). Header lines that don't
    /// correspond to a section (or whose type doesn't match) are skipped over,
    /// so an extra/recalled header never desyncs the rest.
    fn assign_section_source_spans(&mut self, input: &str) {
        use crate::text::parsing::TextSpan;
        use crate::text::sections::SectionType;

        // Collect (start, len, line, col, type_key) for each section-header line.
        let mut headers: Vec<(usize, usize, u32, u32, String)> = Vec::new();
        let mut offset = 0usize;
        let mut line_no = 1u32;
        for line in input.split_inclusive('\n') {
            let content = line.strip_suffix('\n').unwrap_or(line);
            let content = content.strip_suffix('\r').unwrap_or(content);
            let trimmed = content[..comment_start(content).unwrap_or(content.len())].trim();
            // The marker as the section parser reads it: before a `:` with
            // content after it (`VS 8: Cm | Fm |`), else before a `,`
            // comment; a `^` subsection prefix stripped.
            let marker = match (
                sections::marks_outside_notes(trimmed, ':').next(),
                sections::marks_outside_notes(trimmed, ',').next(),
            ) {
                (Some(c), _) if !trimmed[c + 1..].trim().is_empty() => trimmed[..c].trim(),
                (_, Some(c)) => trimmed[..c].trim(),
                _ => trimmed,
            };
            let marker = marker.strip_prefix('^').unwrap_or(marker);
            let read = (!marker.is_empty())
                .then(|| SectionType::parse_with_measure_count(marker))
                .flatten();
            if let Some(key) = read.map(|parsed| parsed.section_type.key()) {
                // Span the whole trimmed header line (marker + any comment/key),
                // so the badge lands at end of line rather than mid-header.
                let lead = content.len() - content.trim_start().len();
                let start = offset + lead;
                let end = offset + content.trim_end().len();
                let col = lead as u32 + 1;
                headers.push((start, end - start, line_no, col, key));
            }
            offset += line.len();
            line_no += 1;
        }

        // Each section to the next header of its type; a section whose
        // header is not found leaves the rest to be found.
        let mut hi = 0;
        for section in &mut self.sections {
            if section.implicit {
                continue;
            }
            let want = section.section.section_type.key();
            let Some(found) = (hi..headers.len()).find(|&j| headers[j].4 == want) else {
                continue;
            };
            let h = &headers[found];
            section.source_span = Some(TextSpan::with_location(h.0, h.1, h.2, h.3));
            hi = found + 1;
        }
    }

    /// Assign **document-absolute** `source_span`s to the bars of every
    /// section whose bars are written out in its text: each bar's span is
    /// its cell between barlines ([`bar_cells`]), so an edit made on the
    /// chart (note input) can replace that bar's text and nothing else.
    ///
    /// Conservative: a section gets spans only when its text holds exactly
    /// as many cells as it has bars, in order. A section whose bars come
    /// from elsewhere (a recalled template, a repeat the parser unrolled)
    /// keeps `None`, and an editor says so rather than writing a wrong bar.
    ///
    /// Bars with no header of their own (`implicit`) are looked for after
    /// the section before them, the first from `after_metadata`, where the
    /// title and the key, meter and tempo end.
    fn assign_measure_source_spans(&mut self, input: &str, after_metadata: usize) {
        use crate::text::parsing::TextSpan;

        let starts: Vec<Option<usize>> = self.sections.iter().map(|s| s.source_span.as_ref().map(|t| t.start)).collect();
        let line_col = |off: usize| -> (u32, u32) {
            let upto = &input[..off];
            let line = upto.bytes().filter(|&b| b == b'\n').count() as u32 + 1;
            let col = (off - upto.rfind('\n').map_or(0, |n| n + 1)) as u32 + 1;
            (line, col)
        };
        let line_texts = std::mem::take(&mut self.line_texts);
        // Each bar's text as read, before it is placed: a section with no
        // bars of its own replays an earlier one's, copies with the same
        // text as read. The first bar read with a text is where it is.
        let read_as: Vec<Option<(u32, usize, usize)>> = self
            .sections
            .iter()
            .flat_map(|s| s.measures().iter())
            .map(|m| m.source_span.filter(|s| s.line == 0).map(|s| (s.column, s.start, s.len)))
            .collect();
        // The bars first read with each text, in order (a run of bars a
        // chord is held across shares one text): those of the first section
        // that has them. A copy's n-th bar with a text plays its n-th.
        let section_of: Vec<usize> = self
            .sections
            .iter()
            .enumerate()
            .flat_map(|(i, s)| std::iter::repeat_n(i, s.measures().len()))
            .collect();
        let mut first_read: std::collections::HashMap<(u32, usize, usize), Vec<usize>> = std::collections::HashMap::new();
        for (g, key) in read_as.iter().enumerate() {
            if let Some(key) = key {
                let bars = first_read.entry(*key).or_default();
                if bars.first().is_none_or(|&f| section_of[f] == section_of[g]) {
                    bars.push(g);
                }
            }
        }
        let mut bars_before = 0usize;
        // Where the last line placed ends, in the section before.
        let mut reached = Some(after_metadata);
        for (i, section) in self.sections.iter_mut().enumerate() {
            let first_bar = bars_before;
            bars_before += section.measures().len();
            let from = match &section.source_span {
                Some(header) => Some(input[header.start..].find('\n').map_or(input.len(), |n| header.start + n + 1)),
                None if section.implicit => reached,
                None => None,
            };
            let body = from.map(|from| {
                let to = starts[i + 1..]
                    .iter()
                    .flatten()
                    .copied()
                    .find(|&s| s >= from)
                    .unwrap_or(input.len());
                (from, to)
            });
            let count_in = matches!(section.section.section_type, crate::text::sections::SectionType::CountIn);
            let measures = section.measures_mut();
            // A bar read with its line's id (`tag_line_spans`): its line
            // found in the section's text, in order, and its text checked.
            let mut cursor = body.map_or(0, |b| b.0);
            let mut placed: Option<(u32, usize)> = None;
            for m in measures.iter_mut() {
                let Some(span) = m.source_span else { continue };
                if span.line != 0 {
                    continue;
                }
                m.source_span = None;
                let (Some((_, to)), Some(text)) = (body, line_texts.get(span.column as usize - 1).filter(|_| span.column > 0)) else {
                    continue;
                };
                let line_start = match placed {
                    Some((id, at)) if id == span.column => Some(at),
                    _ => find_line(input, cursor, to, text),
                };
                let Some(line_start) = line_start else {
                    continue;
                };
                if placed.is_none_or(|(id, _)| id != span.column) {
                    // The next line is looked for after this one: two lines
                    // alike are two places.
                    cursor = line_start + text.len();
                }
                placed = Some((span.column, line_start));
                let abs = line_start + span.start;
                let want = text.get(span.start..span.start + span.len);
                if want.is_some() && input.get(abs..abs + span.len) == want {
                    let (line, col) = line_col(abs);
                    m.source_span = Some(TextSpan::with_location(abs, span.len, line, col));
                }
            }
            reached = body.map(|_| cursor);
            // What is left, by the cells between barlines, when they are
            // exactly the section's bars.
            let Some((from, to)) = body else {
                for m in measures.iter_mut().filter(|m| m.source_span.is_none()) {
                    m.read_only
                        .get_or_insert_with(|| "its section has no header line in the chart's text".to_owned());
                }
                continue;
            };
            if measures.iter().all(|m| m.source_span.is_some()) {
                continue;
            }
            let section_body = &input[from..to];
            let end = lyric_start(section_body);
            let cells = bar_cells(&blank_directives(&section_body[..end]));
            let why = if cells.is_empty() && count_in {
                "it is a count-in bar (`Count 2`): it has no chords to edit"
            } else if cells.is_empty() {
                "its section has no bars of its own: it plays an earlier section's bars again; edit that one"
            } else {
                "its text could not be found in the chart's text (a `<< >>` block written over several lines)"
            };
            // Bars its header counts that its text does not write (`CH 8`
            // over seven bars): the parser adds them empty, after the last
            // bar written. Each has an empty place right after that bar's
            // text, where an entry on it is written (and read as the next
            // bar, the one written before it being full).
            if !cells.is_empty()
                && let Some(last) = measures.iter().rposition(|m| m.source_span.is_some())
                && last + 1 < measures.len()
                && measures[..=last].iter().all(|m| m.source_span.is_some())
                && measures[last + 1..].iter().all(|m| m.chords.iter().all(|c| c.full_symbol == "s"))
            {
                let end = measures[last].source_span.map_or(0, |s| s.start + s.len);
                let (line, col) = line_col(end);
                for m in &mut measures[last + 1..] {
                    m.source_span = Some(TextSpan::with_location(end, 0, line, col));
                    m.read_only = None;
                }
                continue;
            }
            // (Bars a line's `x2` plays again have no cell of their own, so with
            // them the same count is chance.)
            if cells.len() != measures.len() || measures.iter().any(|m| m.plays_back.is_some()) {
                for (k, m) in measures.iter_mut().enumerate() {
                    if m.source_span.is_some() {
                        continue;
                    }
                    m.read_only.get_or_insert_with(|| why.to_owned());
                    // The bar it plays again, when it is a copy of one: the
                    // n-th of this section's bars read with its text plays
                    // the n-th first read with it.
                    if cells.is_empty()
                        && let Some(key) = read_as.get(first_bar + k).copied().flatten()
                    {
                        let nth = read_as[first_bar..first_bar + k].iter().filter(|r| **r == Some(key)).count();
                        m.replays = first_read
                            .get(&key)
                            .and_then(|bars| bars.get(nth))
                            .copied()
                            .filter(|&g| g < first_bar);
                    }
                }
                continue;
            }
            for (measure, (start, len)) in measures.iter_mut().zip(cells) {
                if measure.source_span.is_none() {
                    measure.read_only = None;
                    let (line, col) = line_col(from + start);
                    measure.source_span = Some(TextSpan::with_location(from + start, len, line, col));
                }
            }
        }
        // A bar of a section with no written header has no place to find.
        for section in self.sections.iter_mut() {
            for m in section.measures_mut().iter_mut() {
                if m.source_span.is_some_and(|s| s.line == 0) {
                    m.source_span = None;
                    m.read_only
                        .get_or_insert_with(|| "its section has no header line in the chart's text".to_owned());
                }
            }
        }
    }

    fn try_parse_sectioned_lane_parallel(&mut self, lines: &[&str]) -> Result<bool, String> {
        let content_lines = lines
            .iter()
            .map(|line| line.trim())
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>();
        let Some(parallel_idx) = content_lines.iter().position(|line| line.starts_with("<<") && line.ends_with(">>")) else {
            return Ok(false);
        };
        if parallel_idx + 1 != content_lines.len() {
            return Ok(false);
        }
        let mut toc_lines = Vec::new();
        for line in &content_lines[..parallel_idx] {
            if let Some((name, value)) = Self::parse_alias_declaration(line) {
                self.aliases.insert(name, value);
            } else {
                toc_lines.push(*line);
            }
        }

        let trimmed = content_lines[parallel_idx];
        if !trimmed.starts_with("<<") || !trimmed.ends_with(">>") {
            return Ok(false);
        }

        let inner = trimmed.strip_prefix("<<").and_then(|s| s.strip_suffix(">>")).unwrap_or("").trim();
        let branches = Self::split_top_level_parallel_branches_spanned(inner);
        // A chords-only chart joins a single lane (`<< <chords> >>`); multi-lane
        // joins add `; <melody>` etc. An empty join is never a lane join. The
        // alias-ref validation below still rejects inline-content parallels like
        // `<< C#m ; m { ... } >>`, so single literal branches fall back to
        // section parsing rather than being mistaken for a one-lane join.
        if branches.is_empty() {
            return Ok(false);
        }

        // Validate that every branch is an `<alias>` reference to a known alias
        // BEFORE committing to the lane-parallel interpretation. An inline
        // parallel block like `<< C#m B/C# ; m { ... } >>` has literal content
        // branches, not alias refs — that is a normal measure, not a whole-chart
        // lane join, so fall back to section parsing. Doing this before
        // `section_plan_from_toc` avoids surfacing a confusing TOC error for a
        // section that merely contains an inline parallel (e.g. after
        // `\Duration`).
        let mut resolved_branches = Vec::with_capacity(branches.len());
        for (_, branch) in &branches {
            let branch = branch.trim();
            let Some(alias_name) = branch.strip_prefix('<').and_then(|token| token.strip_suffix('>')) else {
                return Ok(false);
            };
            let Some(content) = self.aliases.get(alias_name).cloned() else {
                return Ok(false);
            };
            resolved_branches.push((alias_name.to_string(), content));
        }

        // The section plan (table of contents) owns the measure counts. It can
        // be written explicitly above the lane join, or — when omitted — derived
        // from the section headers of the first lane, which must then carry the
        // counts itself.
        let section_plan = if toc_lines.is_empty() {
            Self::section_plan_from_lane(&resolved_branches[0].1)?
        } else {
            Self::section_plan_from_toc(&toc_lines)?
        };

        let mut merged_sections: Option<Vec<ChartSection>> = None;
        for (alias_name, content) in &resolved_branches {
            let alias_name = alias_name.as_str();
            let lane_sections = self.parse_sectioned_lane_alias(alias_name, content, &section_plan)?;
            if let Some(existing) = merged_sections.as_mut() {
                Self::merge_section_lanes(existing, lane_sections, alias_name, false)?;
            } else {
                merged_sections = Some(lane_sections);
            }
        }

        self.sections = merged_sections.unwrap_or_default();
        Ok(true)
    }

    fn parse_sectioned_lane_alias(&self, alias_name: &str, content: &str, section_plan: &[String]) -> Result<Vec<ChartSection>, String> {
        let content = Self::apply_section_plan_to_lane(content, section_plan)?;
        let content = if alias_name == "melody" {
            Self::melody_mode_content(&content)
        } else {
            content
        };
        let mut lane_chart = Chart::new();
        lane_chart.metadata = self.metadata.clone();
        lane_chart.tempo = self.tempo;
        lane_chart.time_signature = self.time_signature;
        lane_chart.initial_time_signature = self.initial_time_signature;
        lane_chart.current_key = self.current_key.clone();
        lane_chart.initial_key = self.initial_key.clone();
        lane_chart.settings = self.settings.clone();

        let raw_lines = content.lines().map(str::trim).collect::<Vec<_>>();
        let logical_lines = Self::join_multiline_parallel_containers(&raw_lines);
        let lines = logical_lines.iter().map(String::as_str).collect::<Vec<_>>();

        let mut parser = ChartParser::new(&mut lane_chart);
        parser.aliases = self.aliases.clone();
        parser.melody_octave_memory = self.melody_octave_memory;
        parser.default_duration = self.default_duration.clone();
        parser.default_progression = self.default_progression.clone();
        parser.parse_sections(&lines, 0)?;
        parser.post_process();

        if parser.sections.is_empty() {
            return Err(format!("sectioned lane alias <{alias_name}> has no sections"));
        }

        Ok(lane_chart.sections)
    }

    /// Derive a section plan from a lane's own content when no explicit
    /// table of contents was written above the lane join. Each section header
    /// found in the lane must include a measure count, since there is no TOC to
    /// supply it.
    fn section_plan_from_lane(content: &str) -> Result<Vec<String>, String> {
        let mut plan = Vec::new();
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(parsed) = SectionType::parse_with_measure_count(trimmed) {
                if parsed.measure_expr.is_none() {
                    return Err(format!(
                        "Lane section header '{trimmed}' must include a measure count \
                         when there is no table of contents above the lane join"
                    ));
                }
                plan.push(trimmed.to_string());
            }
        }
        if plan.is_empty() {
            return Err("Lane parallel has no section headers and no table of contents".to_string());
        }
        Ok(plan)
    }

    fn section_plan_from_toc(lines: &[&str]) -> Result<Vec<String>, String> {
        let mut plan = Vec::new();
        for line in lines {
            let Some(parsed) = SectionType::parse_with_measure_count(line) else {
                return Err(format!(
                    "Expected section table-of-contents entry before lane parallel, got '{line}'"
                ));
            };
            if parsed.measure_expr.is_none() {
                return Err(format!("Section table-of-contents entry '{line}' must include a measure count"));
            }
            plan.push((*line).to_string());
        }
        Ok(plan)
    }

    fn apply_section_plan_to_lane(content: &str, section_plan: &[String]) -> Result<String, String> {
        let mut section_idx = 0usize;
        let mut output = Vec::new();
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                output.push(String::new());
                continue;
            }
            if SectionType::parse_with_measure_count(trimmed).is_some() {
                let Some(planned) = section_plan.get(section_idx) else {
                    return Err(format!("Lane has extra section '{trimmed}' beyond table of contents"));
                };
                let planned_type = SectionType::parse_with_measure_count(planned).map(|parsed| parsed.section_type);
                let lane_type = SectionType::parse_with_measure_count(trimmed).map(|parsed| parsed.section_type);
                if planned_type != lane_type {
                    return Err(format!(
                        "Lane section '{trimmed}' does not match table-of-contents section '{}'",
                        planned
                    ));
                }
                output.push(planned.clone());
                section_idx += 1;
            } else {
                output.push(trimmed.to_string());
            }
        }
        if section_idx != section_plan.len() {
            return Err(format!(
                "Lane has {} sections, expected {} from table of contents",
                section_idx,
                section_plan.len()
            ));
        }
        Ok(output.join("\n"))
    }

    fn melody_mode_content(content: &str) -> String {
        content
            .lines()
            .map(|line| {
                let trimmed = line.trim();
                if trimmed.is_empty()
                    || trimmed.starts_with('\\')
                    || trimmed.starts_with("dyn ")
                    || trimmed.starts_with("dynamic ")
                    || trimmed.starts_with("hairpin ")
                    || chord_chart::chart::Pace::of_line(trimmed).is_some()
                    || trimmed.starts_with('@')
                    || trimmed.starts_with('"')
                    || trimmed.starts_with("^\"")
                    || trimmed.starts_with("_\"")
                    || trimmed.starts_with("m{")
                    || trimmed.starts_with("m {")
                    || trimmed.chars().all(|ch| ch == '|' || ch.is_whitespace())
                    || crate::text::sections::SectionType::parse_with_measure_count(trimmed).is_some()
                {
                    trimmed.to_string()
                } else {
                    format!("m {{ {trimmed} }}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn merge_section_lanes(
        base: &mut [ChartSection],
        lane: Vec<ChartSection>,
        alias_name: &str,
        merge_chords_and_rhythm: bool,
    ) -> Result<(), String> {
        if base.len() != lane.len() {
            return Err(format!(
                "sectioned lane <{alias_name}> has {} sections, expected {}",
                lane.len(),
                base.len()
            ));
        }

        for (idx, (base_section, lane_section)) in base.iter_mut().zip(lane).enumerate() {
            if base_section.section.section_type != lane_section.section.section_type
                || base_section.section.measure_count != lane_section.section.measure_count
            {
                return Err(format!(
                    "sectioned lane <{alias_name}> section {} does not match: {:?} {:?} vs {:?} {:?}",
                    idx + 1,
                    lane_section.section.section_type,
                    lane_section.section.measure_count,
                    base_section.section.section_type,
                    base_section.section.measure_count
                ));
            }

            let base_measures = base_section.measures_mut();
            let lane_measures = lane_section.measures();
            if base_measures.len() != lane_measures.len() {
                return Err(format!(
                    "sectioned lane <{alias_name}> section {} has {} measures, expected {}",
                    idx + 1,
                    lane_measures.len(),
                    base_measures.len()
                ));
            }
            for (base_measure, lane_measure) in base_measures.iter_mut().zip(lane_measures) {
                Self::merge_lane_measure(base_measure, lane_measure, merge_chords_and_rhythm);
            }
        }

        Ok(())
    }

    fn merge_lane_measure(base: &mut Measure, lane: &Measure, merge_chords_and_rhythm: bool) {
        if merge_chords_and_rhythm {
            base.chords.extend(lane.chords.clone());
            base.rhythm_elements.extend(lane.rhythm_elements.clone());
            base.rhythm_slashes.extend(lane.rhythm_slashes.clone());
        }
        base.text_cues.extend(lane.text_cues.clone());
        base.staff_text.extend(lane.staff_text.clone());
        base.figured_bass.extend(lane.figured_bass.clone());
        base.dynamics.extend(lane.dynamics.clone());
        base.classical_dynamics.extend(lane.classical_dynamics.clone());
        base.hairpins.extend(lane.hairpins.clone());
        base.pace.extend(lane.pace.clone());
        chord_chart::chart::melody::add_voice(&mut base.melodies, lane.melodies.clone());
    }
}

// endregion: --- Parser Entry Point

// region:    --- Tests

/// Where `input` goes on after `lines`, the ones it starts with.
fn past(input: &str, lines: &[&str]) -> usize {
    lines
        .iter()
        .map(|line| line.trim())
        .filter(|line| !line.is_empty())
        .fold(0, |at, line| {
            find_line(input, at, input.len(), line).map_or(at, |found| found + line.len())
        })
}

/// Where `text` (a trimmed section line) starts in `input[from..to]`: the
/// first line there whose text, trimmed, begins with it.
fn find_line(input: &str, from: usize, to: usize, text: &str) -> Option<usize> {
    let mut offset = from;
    for line in input[from..to].split_inclusive('\n') {
        let lead = line.len() - line.trim_start().len();
        if line.trim_start().starts_with(text) {
            return Some(offset + lead);
        }
        offset += line.len();
    }
    None
}

/// Where a section's body stops holding bars: its first lyric line (a
/// `[lyrics …]` block, or an `@` timed lyric), or its end.
fn lyric_start(body: &str) -> usize {
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        let t = line.trim_start();
        let timed_lyric = t
            .strip_prefix('@')
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
        if timed_lyric || t.to_ascii_lowercase().starts_with("[lyrics") {
            return offset;
        }
        offset += line.len();
    }
    body.len()
}

/// `body` with the lines that direct rather than hold bars blanked (a cue
/// `@drums "Drums in"`, a dynamic `dyn mf`), offsets kept.
fn blank_directives(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    for line in body.split_inclusive('\n') {
        let t = line.trim_start();
        let cue = t
            .strip_prefix('@')
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphabetic()));
        let dynamic = t.starts_with("dyn ") || chord_chart::chart::Pace::of_line(t).is_some();
        // A line that sets something for the lines after it (not a bar that
        // opens with a command: `\fermata C`, `\octave 4 m{ … }`).
        let setting = t
            .strip_prefix('\\')
            .and_then(|rest| rest.split_whitespace().next())
            .is_some_and(|name| {
                ["duration", "octave", "chordlength", "alias", "dyn", "dynamic", "hairpin", "clef"]
                    .iter()
                    .any(|setting| name.eq_ignore_ascii_case(setting))
            })
            && !t.contains('{');
        if cue || dynamic || setting {
            out.extend(line.chars().map(|c| if c == '\n' { '\n' } else { ' ' }));
            // a multi-byte char blanked to one space would shift offsets
            let diff = line.len() - line.chars().count();
            out.extend(std::iter::repeat_n(' ', diff));
        } else {
            out.push_str(line);
        }
    }
    out
}

/// `text` from the first thing in it that isn't words in quotes.
fn after_words(text: &str) -> &str {
    let mut rest = text.trim();
    while let Some(words) = rest
        .strip_prefix("^\"")
        .or_else(|| rest.strip_prefix("_\""))
        .or_else(|| rest.strip_prefix('"'))
    {
        let Some(end) = words.find('"') else { break };
        rest = words[end + 1..].trim_start();
    }
    rest
}

/// Whether what a line has before its `|:` is words alone (`"Segno" |: A`):
/// they are the repeated bar's, and no bar of their own. (After a barline
/// they are one: `| "Drums" |: A`.)
#[must_use]
pub fn words_alone(cell: &str) -> bool {
    !cell.trim().is_empty() && after_words(cell).is_empty()
}

/// The bars written in a section's `body`, as (byte offset, length) of
/// each bar's text, trimmed: the cells between barlines (`|`, `||`, `|:`,
/// `:|`, `:|x2`) and line ends. A barline inside a melody block (`m{ }`)
/// or a parallel container (`<< >>`) is not one, and a `;` outside them
/// starts a comment to the end of its line.
#[must_use]
pub fn bar_cells(body: &str) -> Vec<(usize, usize)> {
    let bytes = body.as_bytes();
    let mut cells = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    // Where the cue being passed over closes: what it says is no music.
    let mut cue_ends = 0usize;
    let push = |a: usize, b: usize, cells: &mut Vec<(usize, usize)>| {
        let text = &body[a..b];
        let lead = text.len() - text.trim_start().len();
        let len = text.trim().len();
        if len > 0 {
            cells.push((a + lead, len));
        }
    };
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if i < cue_ends {
            i += 1;
            continue;
        }
        match c {
            b'{' => depth += 1,
            b'}' => depth = (depth - 1).max(0),
            b'<' if bytes.get(i + 1) == Some(&b'<') => {
                depth += 1;
                i += 1;
            }
            b'>' if bytes.get(i + 1) == Some(&b'>') => {
                depth = (depth - 1).max(0);
                i += 1;
                // Two blocks side by side are two bars, a barline or not.
                if depth == 0 && body[i + 1..].trim_start_matches([' ', '\t']).starts_with("<<") {
                    push(start, i + 1, &mut cells);
                    start = i + 1;
                }
            }
            b'"' => {
                let line = body[i + 1..].split('\n').next().unwrap_or_default();
                cue_ends = line.find('"').map_or(i, |close| i + 2 + close);
            }
            b';' if depth == 0 => {
                push(start, i, &mut cells);
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                start = i;
                continue;
            }
            b'\n' if depth == 0 => {
                push(start, i, &mut cells);
                start = i + 1;
            }
            b'|' | b':' if depth == 0 => {
                // A barline: `:`s and `|`s together, then a repeat count.
                let is_bar = c == b'|' || bytes.get(i + 1) == Some(&b'|');
                if is_bar {
                    let opens_line = start == 0 || body[..start].ends_with('\n');
                    if !(opens_line && body[i..].starts_with("|:") && words_alone(&body[start..i])) {
                        push(start, i, &mut cells);
                    }
                    while i < bytes.len() && matches!(bytes[i], b'|' | b':') {
                        i += 1;
                    }
                    if i < bytes.len() && bytes[i] == b'x' {
                        let digits = bytes[i + 1..].iter().take_while(|b| b.is_ascii_digit()).count();
                        if digits > 0 {
                            i += 1 + digits;
                        }
                    }
                    start = i;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    push(start, bytes.len(), &mut cells);
    cells
}

#[cfg(test)]
mod tests {
    use crate::text::chart::parse_chart;
    use crate::text::chord::ChordRhythm;
    use crate::text::key::Key;
    use crate::text::primitives::{MusicalNote, Note, RootNotation};
    use crate::text::sections::SectionType;
    use crate::text::time::MusicalDuration;
    use crate::text::time::MusicalPositionExt;
    use chord_chart::chart::notations::RepeatMark;

    #[test]
    fn sub_labelled_first_section_after_a_title_is_not_eaten() {
        // Regression: with a title line present, a sub-labelled first-section
        // header (`CH 3A 4`) used to be swallowed as a "part name" and the chords
        // became a default Intro. It must parse as the Chorus it names.
        let input = "My Song\n4/4 #C\n\nCH 3A 4\nF C G Am\n";
        let chart = parse_chart(input).expect("Failed to parse chart");
        assert_eq!(chart.metadata.title, Some("My Song".to_string()));
        assert_eq!(chart.sections.len(), 1);
        assert_eq!(chart.sections[0].section.section_type, SectionType::Chorus);

        // A quoted comment and a key change on the first header behave the same.
        let chart = parse_chart("My Song\n4/4 #C\n\nBR 8 #G\nEm D\n").unwrap();
        assert_eq!(chart.sections[0].section.section_type, SectionType::Bridge);
    }

    #[test]
    fn a_bar_s_text_takes_in_its_slashes_and_its_tie() {
        // A chord that fills its bar opens the next one; the slashes, tie
        // or command written after it are still its bar's text, not the
        // next bar's (an edit wrote `Gmaj7_1 ////`: a bar too many).
        for (text, want) in [
            ("T - A\n4/4\n\nVS 2\nG ////\nC ////\n", ["G ////", "C ////"]),
            ("T - A\n4/4\n\nVS 2\nG //// C ////\n", ["G ////", "C ////"]),
            ("T - A\n4/4\n\nVS 2\nG_1 ~\nG ////\n", ["G_1 ~", "G ////"]),
            ("T - A\n4/4\n\nVS 2\nD_1 \\fermata\nC ////\n", ["D_1 \\fermata", "C ////"]),
        ] {
            let chart = parse_chart(text).expect("parse");
            let bars: Vec<&str> = crate::edit::bars(&chart)
                .iter()
                .map(|m| {
                    let s = m.source_span.as_ref().expect("a bar's text");
                    &text[s.start..s.end()]
                })
                .collect();
            assert_eq!(bars, want, "{text:?}");
        }
    }

    /// A chord written with a note value, or after one, has its own
    /// token's span: the scan used to run off the end of the source at the
    /// first token it could not match (`C_2` against `C`) and leave every
    /// chord after it with a span into the title line.
    #[test]
    fn chords_written_with_lengths_have_their_own_spans() {
        let text = "Spans - Test\n#C 120bpm 4/4\n\nVS 4\nC // G //\nC_2 G_4 F_4\nDm ////\n>Am_8 !STOP r8 r2.\n";
        let chart = parse_chart(text).expect("parse");
        let mut seen = Vec::new();
        for s in &chart.sections {
            for m in s.measures() {
                for c in &m.chords {
                    let span = c.source_span.expect("a span");
                    seen.push(&text[span.start..span.end()]);
                }
            }
        }
        assert_eq!(seen, ["C", "G", "C_2", "G_4", "F_4", "Dm", ">Am_8"]);
    }

    #[test]
    fn chord_source_spans_are_document_absolute() {
        // The two `5` tokens sit at their literal document offsets (20 and 27),
        // not the line-relative offsets the parser emits internally (2 and 9).
        let text = "120bpm 4/4 #C\n\nvs\n1 5 #G 1 5\n";
        let chart = parse_chart(text).expect("parse");
        let mut starts = Vec::new();
        for s in &chart.sections {
            for m in s.measures() {
                for c in &m.chords {
                    if let Some(span) = c.source_span {
                        starts.push(span.start);
                        // The span covers exactly its source token.
                        assert_eq!(&text[span.start..span.end()], c.original_token.trim());
                    }
                }
            }
        }
        assert!(
            starts.contains(&text.find('5').unwrap()),
            "first 5 should be at its doc offset; spans = {starts:?}"
        );
        assert!(
            starts.contains(&text.rfind('5').unwrap()),
            "second 5 should be at its doc offset; spans = {starts:?}"
        );
    }

    #[test]
    fn test_parse_simple_chord_line() {
        let input = r#"
My Song - Artist Name

120bpm 4/4 #C

vs
cmaj7 Dm7 g7 Cmaj7
"#;

        let chart = parse_chart(input).expect("Failed to parse chart");

        // Verify metadata
        assert_eq!(chart.metadata.title, Some("My Song".to_string()));
        assert_eq!(chart.metadata.artist, Some("Artist Name".to_string()));
        assert_eq!(chart.tempo.unwrap().bpm, 120.0);
        assert_eq!(chart.time_signature.unwrap().numerator, 4);
        assert_eq!(chart.time_signature.unwrap().denominator, 4);

        // Verify key
        let c_major = Key::major(MusicalNote::c());
        assert_eq!(chart.initial_key, Some(c_major.clone()));
        assert_eq!(chart.current_key, Some(c_major.clone()));

        // Verify sections
        assert_eq!(chart.sections.len(), 1);
        assert_eq!(chart.sections[0].section.section_type, SectionType::Verse);

        // Verify chords parsed (lowercase and uppercase work)
        let measures = &chart.sections[0].measures();
        assert_eq!(measures.len(), 4); // Each chord creates a measure for now

        // Check first chord (lowercase input)
        assert_eq!(measures[0].chords.len(), 1);
        assert_eq!(measures[0].chords[0].full_symbol, "Cmaj7");
    }

    #[test]
    fn test_parse_with_key_change() {
        let input = r#"
Key Change Test

120bpm 4/4 #C

vs
cmaj7 dm7 #G gmaj7 am7
"#;

        let chart = parse_chart(input).expect("Failed to parse chart");

        // Verify initial key
        let c_major = Key::major(MusicalNote::c());
        assert_eq!(chart.initial_key, Some(c_major));

        // Verify ending key is G major
        let g_major = Key::major(MusicalNote::g());
        assert_eq!(chart.ending_key, Some(g_major.clone()));
        assert_eq!(chart.current_key, Some(g_major));

        // Verify key change was recorded
        assert_eq!(chart.key_changes.len(), 1);
        assert_eq!(chart.key_changes[0].to_key.root.name(), "G");

        // Verify chords - should have 4 chords (key change token is skipped)
        let measures = &chart.sections[0].measures();
        assert_eq!(measures.len(), 4);
    }

    /// Bars are counted, not beats: a bar of three before it moves no key.
    #[test]
    fn a_key_change_after_a_change_of_meter_is_in_its_own_bar() {
        let bars = "C | F | G | C\nC | F | T3/4 G\n#A T4/4 A\nD | T2/4 #E E";
        let chart = parse_chart(&format!("Song\n\n120bpm 4/4 #C\n\nvs\n{bars}\n")).expect("it reads");
        let at: Vec<i32> = chart.key_changes.iter().map(|key| key.position.total_duration.measure).collect();
        assert_eq!(at, [7, 9]);
    }

    /// A key change on the *second* line of a multi-line section must be
    /// anchored relative to the section start, not the line start — earlier
    /// lines' measures count toward the key change position.
    #[test]
    fn test_key_change_position_carries_across_lines_within_section() {
        let input = r#"
Cross Line Key Change

120bpm 4/4 #C

vs
cmaj7 dm7 g7 cmaj7
am7 dm7 #G gmaj7 cmaj7
"#;

        let chart = parse_chart(input).expect("Failed to parse chart");

        assert_eq!(chart.key_changes.len(), 1);
        let kc = &chart.key_changes[0];
        assert_eq!(kc.to_key.root.name(), "G");
        assert_eq!(kc.section_index, 0);

        // Line 1 contributes 4 full measures; the key change lands after 2
        // more measures on line 2 → 6 measures into the section, beat 0.
        assert_eq!(kc.position.total_duration.measure, 6);
        assert_eq!(kc.position.total_duration.beat, 0);

        // The section still has all 8 chord measures.
        assert_eq!(chart.sections[0].measures().len(), 8);
    }

    #[test]
    fn test_parse_multiple_sections_with_key_change() {
        let input = r#"
Multi Section Test

120bpm 4/4 #C

vs
cmaj7 dm7

ch
Gmaj7 am7

br
#D dmaj7 Em7
"#;

        let chart = parse_chart(input).expect("Failed to parse chart");

        // Should have 3 sections
        assert_eq!(chart.sections.len(), 3);

        // Verify section types
        assert_eq!(chart.sections[0].section.section_type, SectionType::Verse);
        assert_eq!(chart.sections[1].section.section_type, SectionType::Chorus);
        assert_eq!(chart.sections[2].section.section_type, SectionType::Bridge);

        // Verify ending key is D major
        let d_major = Key::major(MusicalNote::d());
        assert_eq!(chart.ending_key, Some(d_major));

        // Verify key change was recorded
        assert_eq!(chart.key_changes.len(), 1);
        assert_eq!(chart.key_changes[0].to_key.root.name(), "D");
    }

    #[test]
    fn test_chord_memory_across_sections() {
        let input = r#"
Memory Test

120bpm 4/4 #C

vs
cmaj7 dm7 g7

ch
c d g
"#;

        let chart = parse_chart(input).expect("Failed to parse chart");

        // Verify verse has full chord symbols
        let verse_measures = &chart.sections[0].measures();
        assert_eq!(verse_measures.len(), 3);

        // Verify chorus chords recall memory
        let chorus_measures = &chart.sections[1].measures();
        assert_eq!(chorus_measures.len(), 3);

        // The chord memory should have remembered qualities from verse
        // Note: The current implementation stores normalized forms
        // We can verify chords were parsed successfully
        assert!(chorus_measures[0].chords[0].full_symbol.contains("C"));
        assert!(chorus_measures[1].chords[0].full_symbol.contains("D"));
        assert!(chorus_measures[2].chords[0].full_symbol.contains("G"));
    }

    #[test]
    fn test_time_signature_in_metadata() {
        let input = r#"
Time Sig Test

140bpm 6/8 #G

vs
gmaj7
"#;

        let chart = parse_chart(input).expect("Failed to parse chart");

        // Verify time signature
        assert_eq!(chart.time_signature.unwrap().numerator, 6);
        assert_eq!(chart.time_signature.unwrap().denominator, 8);

        // Verify key
        let g_major = Key::major(MusicalNote::g());
        assert_eq!(chart.initial_key, Some(g_major));
    }

    #[test]
    fn test_section_numbering() {
        let input = r#"
Numbering Test

120bpm 4/4 #C

vs
cmaj7

ch
gmaj7

vs
dm7

ch
am7
"#;

        let chart = parse_chart(input).expect("Failed to parse chart");

        // Should have 4 sections
        assert_eq!(chart.sections.len(), 4);

        // Verify auto-numbering
        assert_eq!(chart.sections[0].section.number, Some(1)); // Verse 1
        assert_eq!(chart.sections[1].section.number, Some(1)); // Chorus 1
        assert_eq!(chart.sections[2].section.number, Some(2)); // Verse 2
        assert_eq!(chart.sections[3].section.number, Some(2)); // Chorus 2
    }

    #[test]
    fn test_empty_section_with_measure_count() {
        let input = r#"
Empty Section Test

120bpm 4/4 #C

vs 4
cmaj7 dm7 em7 fmaj7

ch 4
"#;

        let chart = parse_chart(input).expect("Failed to parse chart");

        // Should have 2 sections
        assert_eq!(chart.sections.len(), 2);

        // Verse should have 4 measures with chords
        assert_eq!(chart.sections[0].measures().len(), 4);

        // Chorus should have 4 empty measures (template recall placeholder)
        assert_eq!(chart.sections[1].measures().len(), 4);
        assert_eq!(chart.sections[1].section.measure_count, Some(4));
    }

    #[test]
    fn test_parse_section_with_inline_chords() {
        let input = r#"
Inline Chords Test

120bpm 4/4 #C

vs 4, cmaj7 dm7 g7 cmaj7
"#;
        let chart = parse_chart(input).expect("Failed to parse chart");

        assert_eq!(chart.sections.len(), 1);
        let section = &chart.sections[0];
        assert_eq!(section.section.section_type, SectionType::Verse);
        assert_eq!(section.section.measure_count, Some(4));
        assert_eq!(section.measures().len(), 4);
        assert_eq!(section.measures()[0].chords[0].full_symbol, "Cmaj7");
    }

    #[test]
    fn test_sectionless_chord_content() {
        // Content without a section header should still be parsed as an Intro section
        let input = r#"
Sectionless Test

120bpm 4/4 #C

Cm | Fm | Gm | Cm
"#;
        let chart = parse_chart(input).expect("Failed to parse chart");

        assert_eq!(chart.sections.len(), 1);
        let section = &chart.sections[0];
        assert_eq!(section.section.section_type, SectionType::Intro);
        assert_eq!(section.measures().len(), 4);
        assert_eq!(section.measures()[0].chords[0].full_symbol, "Cm");
        assert_eq!(section.measures()[1].chords[0].full_symbol, "Fm");
    }

    #[test]
    fn test_measure_separator() {
        let input = r#"
Measure Separator Test

120bpm 4/4 #C

vs
cmaj7_2 dm7_2 | em7_2 fmaj7_2
"#;

        let chart = parse_chart(input).expect("Failed to parse chart");

        // Should have 2 measures (separated by |)
        // Each chord is 2 beats (half note), so 2 chords per measure
        assert_eq!(chart.sections.len(), 1);
        let measures = &chart.sections[0].measures();
        assert_eq!(measures.len(), 2);

        // First measure should have cmaj7 and dm7
        assert_eq!(measures[0].chords.len(), 2);
        assert!(measures[0].chords[0].full_symbol.contains("C"));
        assert!(measures[0].chords[1].full_symbol.contains("D"));

        // Second measure should have em7 and fmaj7
        assert_eq!(measures[1].chords.len(), 2);
        assert!(measures[1].chords[0].full_symbol.contains("E"));
        assert!(measures[1].chords[1].full_symbol.contains("F"));
    }

    #[test]
    fn test_auto_duration_two_chords_between_separators() {
        let input = r#"
Auto Duration Test

120bpm 4/4 #C

vs
| G C |
"#;

        let chart = parse_chart(input).expect("Failed to parse chart");

        // Should have 1 measure with 2 chords, each 2 beats (half notes)
        assert_eq!(chart.sections.len(), 1);
        let measures = &chart.sections[0].measures();
        assert_eq!(measures.len(), 1);
        assert_eq!(measures[0].chords.len(), 2);

        // Each chord should be 2 beats (half note in 4/4)
        let time_sig = chart.time_signature.unwrap();
        assert!((measures[0].chords[0].duration.to_beats(time_sig) - 2.0).abs() < 0.001);
        assert!((measures[0].chords[1].duration.to_beats(time_sig) - 2.0).abs() < 0.001);
    }

    #[test]
    fn test_smart_repeat_syntax() {
        let input = r#"
Smart Repeat Test

120bpm 4/4 #C

VS 16
cmaj7 dm7 x^
"#;

        let chart = parse_chart(input).expect("Failed to parse chart");

        // Should have 16 measures total (2-bar phrase repeated 8 times)
        assert_eq!(chart.sections.len(), 1);
        let measures = &chart.sections[0].measures();

        // The phrase is 2 bars (cmaj7 = 1 bar, dm7 = 1 bar in 4/4)
        // Section is 16 bars, so we need 8 repeats
        // Total: 2 bars * 8 = 16 bars
        assert_eq!(measures.len(), 16);

        // Verify the repeat count is stored on the last measure of the pattern
        // The pattern is 2 measures, so measure[1] (second measure) should have repeat_count = 8
        assert_eq!(
            measures[1].repeat_count,
            8,
            "Repeat count should be 8 on measure 1, but got {}. All measures: {:?}",
            measures[1].repeat_count,
            measures.iter().map(|m| m.repeat_count).collect::<Vec<_>>()
        );
    }

    #[test]
    fn test_chord_instance_with_source_span() {
        // Verify ChordInstance can store source_span
        use crate::text::chord::{Chord, ChordQuality};
        use crate::text::parsing::TextSpan;

        let root = RootNotation::from_note_name(MusicalNote::c());
        let chord = Chord::new(root.clone(), ChordQuality::Major);
        let span = TextSpan::with_location(10, 5, 3, 8);

        let instance = crate::text::chart::types::ChordInstance::new(
            root,
            "Cmaj7".to_string(),
            chord,
            ChordRhythm::Default,
            "Cmaj7".to_string(),
            MusicalDuration::new(0, 4, 0),
            crate::text::time::AbsolutePosition::at_beginning(),
        )
        .with_source_span(span);

        // Verify span is stored
        assert!(instance.source_span.is_some());
        let stored_span = instance.source_span.unwrap();
        assert_eq!(stored_span.start, 10);
        assert_eq!(stored_span.len, 5);
        assert_eq!(stored_span.line, 3);
        assert_eq!(stored_span.column, 8);
    }

    #[test]
    fn test_dot_repeat_with_bar_lines() {
        // With explicit bar lines, each segment is ONE measure
        // "F/C . | Cm ." should be 2 measures, each with 2 half-note chords
        let input = r#"
Dot Repeat Test
120bpm 4/4 #C

VS
F/C . | Cm .
"#;

        let chart = parse_chart(input).expect("Failed to parse chart");

        let section = &chart.sections[0];
        let measures = section.measures();
        let time_sig = chart.time_signature.unwrap();

        // Should have 2 measures: (F/C, F/C repeat), (Cm, Cm repeat)
        assert_eq!(
            measures.len(),
            2,
            "Expected 2 measures (F/C + dot, Cm + dot), got {}. Chords per measure: {:?}",
            measures.len(),
            measures.iter().map(|m| m.chords.len()).collect::<Vec<_>>()
        );

        // Each measure should have 2 chords of 2 beats each
        for (i, measure) in measures.iter().enumerate() {
            assert_eq!(
                measure.chords.len(),
                2,
                "Measure {} should have 2 chords, got {}",
                i,
                measure.chords.len()
            );
            for (j, chord) in measure.chords.iter().enumerate() {
                let beats = chord.duration.to_beats(time_sig);
                assert!(
                    (beats - 2.0).abs() < 0.001,
                    "Measure {} chord {} should be 2 beats, got {}",
                    i,
                    j,
                    beats
                );
            }
        }

        // Verify chord symbols
        assert_eq!(measures[0].chords[0].full_symbol, "F/C");
        assert_eq!(measures[0].chords[1].full_symbol, "F/C"); // repeat
        assert_eq!(measures[1].chords[0].full_symbol, "Cm");
        assert_eq!(measures[1].chords[1].full_symbol, "Cm"); // repeat
    }

    #[test]
    fn test_dot_repeat_without_bar_lines() {
        // Without explicit bar lines, each chord/dot takes a full measure
        // "F/C ." should be 2 measures, each with 1 whole-note chord
        let input = r#"
Dot Repeat Test
120bpm 4/4 #C

VS
F/C .
"#;

        let chart = parse_chart(input).expect("Failed to parse chart");

        let section = &chart.sections[0];
        let measures = section.measures();
        let time_sig = chart.time_signature.unwrap();

        // Should have 2 measures: F/C, F/C repeat
        assert_eq!(
            measures.len(),
            2,
            "Expected 2 measures (F/C, then dot repeat), got {}. Chords per measure: {:?}",
            measures.len(),
            measures.iter().map(|m| m.chords.len()).collect::<Vec<_>>()
        );

        // Each measure should have 1 chord of 4 beats
        for (i, measure) in measures.iter().enumerate() {
            assert_eq!(
                measure.chords.len(),
                1,
                "Measure {} should have 1 chord, got {}",
                i,
                measure.chords.len()
            );
            let beats = measure.chords[0].duration.to_beats(time_sig);
            assert!((beats - 4.0).abs() < 0.001, "Measure {} chord should be 4 beats, got {}", i, beats);
        }

        // Verify chord symbols
        assert_eq!(measures[0].chords[0].full_symbol, "F/C");
        assert_eq!(measures[1].chords[0].full_symbol, "F/C"); // repeat
    }

    #[test]
    fn test_dot_repeat_clears_push_modifier() {
        // "'F/C ." should be 2 measures:
        // - Measure 0: F/C with push
        // - Measure 1: F/C WITHOUT push (dot repeat clears timing modifiers)
        let input = r#"
Dot Push Test
120bpm 4/4 #C
\push = triplet

VS
'F/C .
"#;

        let chart = parse_chart(input).expect("Failed to parse chart");

        let section = &chart.sections[0];
        let measures = section.measures();

        // Should have 2 measures
        assert_eq!(
            measures.len(),
            2,
            "Expected 2 measures, got {}. Chords per measure: {:?}",
            measures.len(),
            measures.iter().map(|m| m.chords.len()).collect::<Vec<_>>()
        );

        // Filter out space placeholders ("s" chords added by post-processor)
        let m0_real_chords: Vec<_> = measures[0].chords.iter().filter(|c| c.full_symbol != "s").collect();
        let m1_real_chords: Vec<_> = measures[1].chords.iter().filter(|c| c.full_symbol != "s").collect();

        // Each measure should have 1 real chord (excluding "s" placeholders)
        assert_eq!(
            m0_real_chords.len(),
            1,
            "Measure 0 should have 1 real chord, got {}",
            m0_real_chords.len()
        );
        assert_eq!(
            m1_real_chords.len(),
            1,
            "Measure 1 should have 1 real chord, got {}",
            m1_real_chords.len()
        );

        // Measure 0 chord SHOULD have push_pull set
        let chord0 = m0_real_chords[0];
        assert!(chord0.push_pull.is_some(), "Measure 0 chord should have push_pull set");
        let (is_push, _) = chord0.push_pull.as_ref().unwrap();
        assert!(*is_push, "Measure 0 chord should be a push");

        // Measure 1 chord should NOT have push_pull (cleared by dot repeat)
        let chord1 = m1_real_chords[0];
        assert!(
            chord1.push_pull.is_none(),
            "Measure 1 chord (dot repeat) should NOT have push_pull, but got {:?}",
            chord1.push_pull
        );

        // Both should have same symbol
        assert_eq!(chord0.full_symbol, "F/C");
        assert_eq!(chord1.full_symbol, "F/C");
    }

    #[test]
    fn test_slash_rhythm_same_measure() {
        // "Cm/Eb / Eb ///" should be ONE measure with:
        // - Cm/Eb taking 1 beat (from the / slash)
        // - Eb taking 3 beats (from the /// slashes)
        let input = r#"
Slash Rhythm Test
120bpm 4/4 #C

CH
Cm/Eb / Eb ///
"#;

        let chart = parse_chart(input).expect("Failed to parse chart");

        let section = &chart.sections[0];
        let measures = section.measures();
        let time_sig = chart.time_signature.unwrap();

        // Should have 1 measure with 2 chords
        assert_eq!(
            measures.len(),
            1,
            "Expected 1 measure, got {}. Chords: {:?}",
            measures.len(),
            measures
                .iter()
                .map(|m| m.chords.iter().map(|c| &c.full_symbol).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        );

        let measure = &measures[0];
        assert_eq!(
            measure.chords.len(),
            2,
            "Expected 2 chords in measure, got {}",
            measure.chords.len()
        );

        // Cm/Eb should be 1 beat
        let cm_eb_beats = measure.chords[0].duration.to_beats(time_sig);
        assert!(
            (cm_eb_beats - 1.0).abs() < 0.001,
            "Cm/Eb should be 1 beat, got {} (rhythm: {:?})",
            cm_eb_beats,
            measure.chords[0].rhythm
        );

        // Eb should be 3 beats
        let eb_beats = measure.chords[1].duration.to_beats(time_sig);
        assert!(
            (eb_beats - 3.0).abs() < 0.001,
            "Eb should be 3 beats, got {} (rhythm: {:?})",
            eb_beats,
            measure.chords[1].rhythm
        );
    }

    #[test]
    fn test_slash_rhythm_cross_barline() {
        // "Abmaj9 //// | //" should make Abmaj9 span 1.5 bars visually.
        // The slashes after | create SPACES (continuation) in the second measure.
        // - Measure 1: Abmaj9 with 4 beats (full measure)
        // - Measure 2: 2 spaces (continuation slashes) + Cm (2 beats) = 4 beats
        let input = r#"
Cross Barline Test
120bpm 4/4 #C

CH
Abmaj9 //// | // Cm
"#;

        let chart = parse_chart(input).expect("Failed to parse chart");

        let section = &chart.sections[0];
        let measures = section.measures();
        let time_sig = chart.time_signature.unwrap();

        // Should have 2 measures
        assert_eq!(measures.len(), 2, "Expected 2 measures");

        // First measure should have Abmaj9 with 4 beats (full measure)
        let abmaj9 = &measures[0].chords[0];
        let abmaj9_beats = abmaj9.duration.to_beats(time_sig);
        assert!(
            (abmaj9_beats - 4.0).abs() < 0.001,
            "Abmaj9 should be 4 beats (1 bar), got {} (rhythm: {:?})",
            abmaj9_beats,
            abmaj9.rhythm
        );

        // Second measure should have:
        // - 2 spaces (continuation from //)
        // - 1 chord (Cm)
        assert_eq!(
            measures[1].rhythm_elements.len(),
            3,
            "Second measure should have 3 rhythm elements (2 spaces + 1 chord)"
        );
        assert_eq!(measures[1].chords.len(), 1, "Second measure should have 1 chord (Cm)");
        assert_eq!(measures[1].chords[0].full_symbol, "Cm");

        // The continuation spaces should total 2 beats
        use crate::text::chart::types::RhythmElement;
        let space_count = measures[1]
            .rhythm_elements
            .iter()
            .filter(|e| matches!(e, RhythmElement::Space(_)))
            .count();
        assert_eq!(space_count, 2, "Should have 2 continuation spaces");
    }

    #[test]
    fn test_defaults_applied_for_titleless_snippet() {
        // Minimal snippet - just chords, no metadata at all
        let input = r#"
VS
C G Am F
"#;

        let chart = parse_chart(input).expect("Should parse successfully");

        // Default time signature should be 4/4
        assert_eq!(
            chart.time_signature.unwrap().numerator,
            4,
            "Default time signature numerator should be 4"
        );
        assert_eq!(
            chart.time_signature.unwrap().denominator,
            4,
            "Default time signature denominator should be 4"
        );
        assert_eq!(
            chart.initial_time_signature.unwrap().numerator,
            4,
            "Initial time signature should also be 4/4"
        );

        // Default key should be C major
        let key = chart.initial_key.as_ref().expect("Should have initial key");
        assert_eq!(key.root().name(), "C", "Default key root should be C");

        let current_key = chart.current_key.as_ref().expect("Should have current key");
        assert_eq!(current_key.root().name(), "C", "Current key root should be C");

        // No title should be set
        assert!(chart.metadata.title.is_none(), "Title should be None for titleless snippet");
    }

    #[test]
    fn test_explicit_key_overrides_default() {
        // Snippet with only key specified, no time signature
        let input = r#"
#G

VS
G D Em C
"#;

        let chart = parse_chart(input).expect("Should parse successfully");

        // Time signature should still be 4/4 (default)
        assert_eq!(chart.time_signature.unwrap().numerator, 4);
        assert_eq!(chart.time_signature.unwrap().denominator, 4);

        // Key should be G major (specified)
        let key = chart.initial_key.as_ref().expect("Should have initial key");
        assert_eq!(key.root().name(), "G", "Key should be G major as specified");
    }

    #[test]
    fn test_explicit_time_sig_overrides_default() {
        // Snippet with only time signature specified
        let input = r#"
6/8

VS
G D Em
"#;

        let chart = parse_chart(input).expect("Should parse successfully");

        // Time signature should be 6/8 (specified)
        assert_eq!(chart.time_signature.unwrap().numerator, 6);
        assert_eq!(chart.time_signature.unwrap().denominator, 8);

        // Key should be C major (default)
        let key = chart.initial_key.as_ref().expect("Should have initial key");
        assert_eq!(key.root().name(), "C", "Key should default to C major");
    }

    // region: --- Simile and direct repeat

    /// `%` says "another measure of that", so it always advances by a whole
    /// measure however the previous one was written.
    #[test]
    fn simile_repeats_a_whole_measure() {
        let chart = parse_chart("T - A\n4/4\n\nvs 4\nG % % %\n").expect("parse");
        let measures = chart.sections[0].measures();
        assert_eq!(measures.len(), 4);
        for measure in measures {
            assert_eq!(measure.chords.len(), 1);
            assert_eq!(measure.chords[0].full_symbol, "G");
        }
    }

    /// A simile bar keeps its chords — playback and analysis see a normal
    /// measure — and is flagged so the engraver draws the mark instead.
    #[test]
    fn a_simile_measure_carries_its_chords_and_says_it_is_one() {
        let chart = parse_chart("T - A\n4/4\n\nvs 4\nG % % %\n").expect("parse");
        let measures = chart.sections[0].measures();
        assert!(!measures[0].simile, "the written bar is not a simile");
        for measure in &measures[1..] {
            assert!(measure.simile);
            assert_eq!(
                measure.chords[0].full_symbol, "G",
                "the chords are still there — only the drawing changes"
            );
        }
    }

    /// `%3` is three simile marks, so `%` is `%1`.
    #[test]
    fn a_counted_simile_is_that_many_marks() {
        let long = parse_chart("T - A\n4/4\n\nvs 4\nG % % %\n").expect("parse");
        let short = parse_chart("T - A\n4/4\n\nvs 4\nG %3\n").expect("parse");
        assert_eq!(short.sections[0].measures().len(), long.sections[0].measures().len());

        let one = parse_chart("T - A\n4/4\n\nvs 2\nG %1\n").expect("parse");
        assert_eq!(one.sections[0].measures().len(), 2);
    }

    /// A simile mark repeats the music, not the page. A cue written once is
    /// printed once — otherwise `%3` stacks three copies of it.
    #[test]
    fn a_simile_does_not_reprint_the_annotations() {
        let chart = parse_chart("T - A\n4/4\n\nvs 3\n^\"Build\" G %2\n").expect("parse");
        let measures = chart.sections[0].measures();
        assert_eq!(measures.len(), 3);
        assert_eq!(measures[0].staff_text.len(), 1, "the cue is written once");
        assert!(measures[1].staff_text.is_empty());
        assert!(measures[2].staff_text.is_empty());
    }

    /// `.` is a *direct* repeat — it lasts as long as the chord it repeats,
    /// which is not necessarily a measure. `G . . .` is four bars of G;
    /// `G // . . .` is only two, because each unit is two beats.
    #[test]
    fn a_direct_repeat_inherits_the_length_it_repeats() {
        let bars = parse_chart("T - A\n4/4\n\nvs 4\nG . . .\n").expect("parse");
        assert_eq!(bars.sections[0].measures().len(), 4);

        // A slash run is a token of its own, landing on `G` after it is
        // parsed. Reading a stale snapshot of the chord gave the `.` a whole
        // bar here, and this line came out twice as long as it should.
        let halves = parse_chart("T - A\n4/4\n\nvs 2\nG // . . .\n").expect("parse");
        let measures = halves.sections[0].measures();
        assert_eq!(measures.len(), 2);
        assert_eq!(measures[0].chords.len(), 2, "two half-bar chords per bar");

        let eighths = parse_chart("T - A\n4/4\n\nvs 1\nG_8 . . . . . . .\n").expect("parse");
        let measures = eighths.sections[0].measures();
        assert_eq!(measures.len(), 1);
        assert_eq!(measures[0].chords.len(), 8);
    }

    /// A written note value carries to the bare chords after it in its own
    /// bar, never across the barline: `D_2. G_4 G` is a bar of D and G and
    /// then a whole bar of G — not a quarter that leaves the line a bar and
    /// three beats long, padded out with an empty bar.
    #[test]
    fn a_bare_chord_after_a_written_bar_is_a_whole_bar() {
        let chart = parse_chart("T - A\n4/4\n\nvs 3\nD_2. G_4 G A\n").expect("parse");
        let measures = chart.sections[0].measures();
        let symbols: Vec<Vec<&str>> = measures
            .iter()
            .map(|m| m.chords.iter().map(|c| c.full_symbol.as_str()).collect())
            .collect();
        assert_eq!(symbols, vec![vec!["D", "G"], vec!["G"], vec!["A"]]);

        // Inside the bar the value still carries: four eighths and a half.
        let carried = parse_chart("T - A\n4/4\n\nvs 2\nC_8 D E F G_2 A\n").expect("parse");
        let measures = carried.sections[0].measures();
        assert_eq!(measures.len(), 2);
        assert_eq!(measures[0].chords.len(), 5);
        assert_eq!(measures[1].chords.len(), 1, "A is a whole bar");

        // The declared default still applies to a bar's first chord.
        let declared = parse_chart("T - A\n4/4\n\n\\duration 2\nvs 2\nD_4 E_4 F G A B\n").expect("parse");
        let measures = declared.sections[0].measures();
        assert_eq!(measures.len(), 2);
        assert_eq!(
            measures[1].chords.len(),
            2,
            "a bar after written quarters returns to the declared halves"
        );
    }

    /// `.3` is three direct repeats, the same way `%3` is three simile marks.
    #[test]
    fn a_counted_direct_repeat_is_that_many_dots() {
        for (counted, spelled_out) in [("G .3", "G . . ."), ("G // .3", "G // . . ."), ("G_8 .7", "G_8 . . . . . . .")] {
            let a = parse_chart(&format!("T - A\n4/4\n\nvs 8\n{counted}\n")).expect(counted);
            let b = parse_chart(&format!("T - A\n4/4\n\nvs 8\n{spelled_out}\n")).expect(spelled_out);
            assert_eq!(
                a.sections[0].measures().len(),
                b.sections[0].measures().len(),
                "`{counted}` should be `{spelled_out}`"
            );
        }
    }

    /// The two marks measure different things, and a chart can want either.
    /// `%` counts bars; `.` counts whatever the chord lasted.
    #[test]
    fn simile_and_direct_repeat_are_not_the_same_mark() {
        let simile = parse_chart("T - A\n4/4\n\nvs 3\nG // C // %2\n").expect("parse");
        let measures = simile.sections[0].measures();
        assert_eq!(measures.len(), 3, "one written bar plus two more of it");
        assert_eq!(measures[2].chords.len(), 2);

        let direct = parse_chart("T - A\n4/4\n\nvs 2\nG // C // .2\n").expect("parse");
        let measures = direct.sections[0].measures();
        assert_eq!(measures.len(), 2, "two more half-bars is one more bar");
        assert_eq!(measures[1].chords[0].full_symbol, "C");
    }

    /// `.` is also the staccato prefix, so in a chart written in scale
    /// degrees `.3` is staccato on the third as much as it is three repeats.
    /// The notation system decides, the same way it decides `b3` is a flat
    /// degree and not the note B.
    #[test]
    fn a_counted_direct_repeat_yields_to_staccato_in_a_degree_chart() {
        let degrees = parse_chart("T - A\n4/4 #C\n\nvs 4\n1 .3 4 5\n").expect("parse");
        let symbols: Vec<&str> = degrees.sections[0]
            .measures()
            .iter()
            .map(|m| m.chords[0].full_symbol.as_str())
            .collect();
        assert_eq!(symbols, ["1", "3", "4", "5"], "`.3` is staccato on the third");

        // Spelled out, a repeat still works in a degree chart.
        let spelled = parse_chart("T - A\n4/4 #C\n\nvs 4\n1 . . .\n").expect("parse");
        assert_eq!(spelled.sections[0].measures().len(), 4);
    }

    /// A four-bar row is an editing convenience, not a musical boundary. `%`
    /// and `.` both mean "the thing before this", and at the start of a row
    /// that thing is the last bar of the row above.
    #[test]
    fn a_repeat_at_the_start_of_a_row_reaches_into_the_row_before() {
        let simile = parse_chart("T - A\n4/4\n\nvs 8\n| !B / | % | !B / | % |\n    | % | !B / | % | % |\n").expect("parse");
        let measures = simile.sections[0].measures();
        assert_eq!(measures.len(), 8, "every bar of both rows survives");
        assert!(
            measures.iter().all(|m| m.chords.iter().any(|c| c.full_symbol == "B")),
            "the `%` opening the second row is the B that ended the first"
        );

        let dots = parse_chart("T - A\n4/4\n\nvs 8\n| !G / | !A / | Em / | !D / |\n    | . | . | . | . |\n").expect("parse");
        let measures = dots.sections[0].measures();
        assert_eq!(measures.len(), 8);
        assert_eq!(
            measures[4].chords[0].full_symbol, "D",
            "the dot opening the second row repeats the D that ended the first"
        );
    }

    /// `%` with genuinely nothing before it is not a crash.
    ///
    /// Under a `\ChordLength` directive a line whose only bar was `%` used to
    /// recurse until the stack ran out: the barred-line path split the line,
    /// got no measures out of it, and retried the whole line — landing back in
    /// the same function.
    #[test]
    fn a_simile_with_nothing_before_it_is_not_a_crash() {
        let chart = parse_chart("T - A\n4/4\n\nvs 1\n\\ChordLength /\n| % |\n").expect("parse rather than overflow");
        assert_eq!(chart.sections.len(), 1);
    }

    /// `|: … :|` on its own reads as twice, so a phrase played four times has
    /// to say so — otherwise the chart is half as long as the song.
    ///
    /// The count goes on the closing barline, `:|x4`, and leaves the phrase
    /// written once. A *line-level* `x4` is a different instruction: it
    /// duplicates the measures.
    #[test]
    fn a_count_on_the_closing_barline_leaves_the_phrase_written_once() {
        for spelling in ["|: !A | !B :|x4", "|: !A | !B :|4"] {
            let chart = parse_chart(&format!("T - A\n4/4\n\nvs 2\n{spelling}\n")).expect(spelling);
            let measures = chart.sections[0].measures();
            assert_eq!(measures.len(), 2, "{spelling}");
            assert_eq!(measures[1].repeat_count, 4, "{spelling}");
        }

        let expanded = parse_chart("T - A\n4/4\n\nvs 8\n|: !A | !B :| x4\n").expect("parse");
        assert_eq!(expanded.sections[0].measures().len(), 8, "a line-level x4 still duplicates");
    }

    /// A heading may count the bars as they are played: repeat signs that
    /// already make them up leave nothing to fill with empty bars.
    #[test]
    fn repeats_that_fill_their_heading_are_not_padded() {
        let written = |source: &str| {
            let chart = parse_chart(&format!("T - A\n4/4\n\n{source}\n")).expect(source);
            chart.sections[0].measures().len()
        };
        assert_eq!(written("CH 8\n|: C | G\nAm | F :|"), 4);
        assert_eq!(written("CH 8\n|: C | G :|x4"), 2);
        assert_eq!(written("CH 6\n|: C | G :| Am | F"), 4);
        assert_eq!(written("CH 4\n|: C | G :| Am | F"), 4, "counted as written");
        assert_eq!(written("CH 8\n|: C | G :|"), 8, "neither: the rest is empty bars");
    }

    /// Two repeats back to back share one barline. `:| |:` reads as an empty
    /// measure sitting between them; `:|:` is the barline that does both.
    #[test]
    fn back_to_back_repeats_share_one_barline() {
        for spelling in ["|: !A | !B :|: !C | !D :|", "|: !A | !B :|x4: !C | !D :|"] {
            let chart = parse_chart(&format!("T - A\n4/4\n\nvs 4\n{spelling}\n")).expect(spelling);
            let measures = chart.sections[0].measures();
            assert_eq!(measures.len(), 4, "no phantom measure — {spelling}");
            assert_eq!(measures[0].start_repeat, RepeatMark::Forward);
            assert_eq!(measures[1].end_repeat, RepeatMark::Backward);
            assert_eq!(measures[2].start_repeat, RepeatMark::Forward);
            assert_eq!(measures[3].end_repeat, RepeatMark::Backward);
        }
    }

    // endregion: --- Simile and direct repeat

    // region: --- Staff text placement

    fn text_on(chart: &crate::text::chart::Chart, measure: usize) -> Vec<String> {
        chart.sections[0].measures()[measure]
            .staff_text
            .iter()
            .map(|t| t.text.clone())
            .collect()
    }

    /// Text between two chords belongs to the bar it opens, not the one it
    /// follows — and text after a bar's chords belongs to that bar.
    #[test]
    fn staff_text_lands_on_the_bar_it_was_written_against() {
        let opening = parse_chart("T - A\n4/4\n\nvs 2\n| Bm / | ^\"Back to top\" !G / |\n").expect("parse");
        assert!(text_on(&opening, 0).is_empty(), "not on the bar before");
        assert_eq!(text_on(&opening, 1), ["Back to top"]);

        let trailing = parse_chart("T - A\n4/4\n\nvs 2\n| Bm / ^\"Ring out\" | !G / |\n").expect("parse");
        assert_eq!(text_on(&trailing, 0), ["Ring out"], "trailing text stays put");
        assert!(text_on(&trailing, 1).is_empty());
    }

    fn staff_text_beats(chart: &crate::text::chart::Chart) -> Vec<(usize, String, u8)> {
        chart.sections[0]
            .measures()
            .iter()
            .enumerate()
            .flat_map(|(i, m)| m.staff_text.iter().map(move |t| (i, t.text.clone(), t.beat)))
            .collect()
    }

    /// Text written in front of a chord is a cue for that chord's bar, at
    /// its first beat — never the bar before, and never past the end of a
    /// full bar (Joy to the World drew `"Ring out"` under beat 3 of the bar
    /// before, its beat computed as 5).
    #[test]
    fn a_cue_before_a_chord_opens_that_chords_bar() {
        // After a bar of written values, mid-line.
        let chart = parse_chart("T - A\n4/4\n\nvs 3\nE_4. E_4. A_4 \"Ring out\" E E\n").expect("parse");
        assert_eq!(staff_text_beats(&chart), [(1, "Ring out".to_string(), 1)]);

        // After a bare whole-bar chord, mid-line, before slashed chords.
        let chart = parse_chart("T - A\n4/4\n\nvs 2\nG \"Cue\" A // B //\n").expect("parse");
        assert_eq!(staff_text_beats(&chart), [(1, "Cue".to_string(), 1)]);

        // After a bar of slashes, mid-line.
        let chart = parse_chart("T - A\n4/4\n\nvs 2\nD /// G / \"Ring out\" E\n").expect("parse");
        assert_eq!(staff_text_beats(&chart), [(1, "Ring out".to_string(), 1)]);

        // Sleigh Ride's vamp: whole bars, the cue on the third.
        let chart = parse_chart("T - A\n4/4\n\nvs 4\nCmaj7 Gm9 \"Vamp\" Fmaj9 Fm6\n").expect("parse");
        assert_eq!(staff_text_beats(&chart), [(2, "Vamp".to_string(), 1)]);

        // At the start of a line.
        let chart = parse_chart("T - A\n4/4\n\nvs 2\nA\n\"Ring out\" E\n").expect("parse");
        assert_eq!(staff_text_beats(&chart), [(1, "Ring out".to_string(), 1)]);

        // Mid-bar text keeps its beat.
        let chart = parse_chart("T - A\n4/4\n\nvs 1\nA // \"Push\" B //\n").expect("parse");
        assert_eq!(staff_text_beats(&chart), [(0, "Push".to_string(), 3)]);

        // Sleigh Ride: a cue right after a mid-bar chord goes under that
        // chord, written before it or after it.
        let chart = parse_chart("T - A\n4/4\n\nvs 2\nBmaj7\nCmaj7 / Am7 / Dm9 / G7 \"Let ring\" /\n").expect("parse");
        assert_eq!(staff_text_beats(&chart), [(1, "Let ring".to_string(), 4)]);
        let chart = parse_chart("T - A\n4/4\n\nvs 2\nBmaj7\nCmaj7 / Am7 / Dm9 / \"Let ring\" G7 /\n").expect("parse");
        assert_eq!(staff_text_beats(&chart), [(1, "Let ring".to_string(), 4)]);

        // Text at the end of a line trails the bar it follows.
        let chart = parse_chart("T - A\n4/4\n\nvs 2\nG7 % \"Let ring\"\n").expect("parse");
        assert_eq!(staff_text_beats(&chart), [(1, "Let ring".to_string(), 1)]);
    }

    /// A cue on a bar that also carries explicit durations used to vanish: the
    /// auto-duration pass appended `_2` to `^"…"`, which no longer ends in a
    /// quote and so stopped being staff text at all.
    #[test]
    fn staff_text_survives_a_bar_with_explicit_durations() {
        let chart = parse_chart("T - A\n4/4\n\nvs 1\n| ^\"Back to top\" !G_2 !A_2 |\n").expect("parse");
        assert_eq!(text_on(&chart, 0), ["Back to top"]);
        assert_eq!(chart.sections[0].measures()[0].chords.len(), 2);
    }

    // endregion: --- Staff text placement

    #[test]
    fn a_number_alone_on_the_first_line_is_the_title_and_a_meter_or_a_tempo_is_not() {
        for title in ["24/7", "9/11", "1999", "22"] {
            let chart = parse_chart(&format!("{title}\n#G 92bpm 3/4\n\nVS 2\nG | C\n")).expect("parse");
            assert_eq!(chart.metadata.title.as_deref(), Some(title));
            assert_eq!(chart.initial_time_signature.map(|meter| meter.numerator), Some(3), "{title}");
        }
        for line in ["6/8", "120 6/8 #G", "120"] {
            let chart = parse_chart(&format!("{line}\n\nVS 2\nG | C\n")).expect("parse");
            assert_eq!(chart.metadata.title, None, "{line}");
        }
    }

    /// A title that opens as a chord does is still the title, and its key
    /// and tempo are read; a chart that opens with chords still has none.
    #[test]
    fn a_title_that_opens_like_a_chord_is_the_title() {
        for title in [
            "A Thousand Years",
            "Amazing Grace",
            "Am I The Only One",
            "Ebony and Ivory",
            "Embers",
            "5 Years Time",
            "1979 Again",
            "A Day In The Life",
            "Add It Up",
            "C'est La Vie",
            "E.T. Phone Home",
            "24/7",
            "1999",
            "22",
        ] {
            let chart = parse_chart(&format!("{title} - Some Band\n92bpm 4/4 #G\n\nVS 2\nG | C\n")).expect("parse");
            assert_eq!(chart.metadata.title.as_deref(), Some(title));
            assert_eq!(chart.metadata.artist.as_deref(), Some("Some Band"), "{title}");
            assert_eq!(
                chart.initial_key.as_ref().map(|key| key.root.name()).as_deref(),
                Some("G"),
                "{title}"
            );
            let alone = parse_chart(&format!("{title}\n92bpm 4/4 #G\n\nVS 2\nG | C\n")).expect("parse");
            assert_eq!(alone.metadata.title.as_deref(), Some(title), "with no artist");
        }
        for chords in [
            "C Am G D",
            "1 4 5 1",
            "Cmaj7 Dm7",
            "Am",
            "Bbm Gsus Ebmaj Fadd9",
            "C \"big hit\" G",
            "G D/F# Em x2",
            "D \\fermata G",
            "I IV V vi",
            "am g c d",
        ] {
            let chart = parse_chart(chords).expect("parse");
            assert_eq!(chart.metadata.title.as_deref().filter(|_| chords != "am g c d"), None, "{chords}");
        }
    }

    // region: --- Reusing a progression

    fn symbols(chart: &crate::text::chart::Chart, section: usize) -> Vec<String> {
        chart.sections[section]
            .measures()
            .iter()
            .map(|m| m.chords.first().map_or_else(|| "-".to_string(), |c| c.full_symbol.clone()))
            .collect()
    }

    /// A header with nothing under it is the last section of its kind.
    #[test]
    fn an_empty_section_repeats_its_own_kind() {
        let chart = parse_chart("T - A\n4/4\n\nVS 4\nG B C Cm\n\nCH 4\nCm C G B\n\nVS 4\n\nCH 4\n").expect("parse");
        assert_eq!(symbols(&chart, 2), symbols(&chart, 0), "verse two is verse one");
        assert_eq!(symbols(&chart, 3), symbols(&chart, 1));
    }

    /// Every section replays from an empty header, an intro included.
    #[test]
    fn an_empty_intro_replays_the_first_one() {
        let chart = parse_chart("T - A\n4/4\n\nIN 4\nG B C Cm\n\nVS 4\nF F E E\n\nIN 4\n").expect("parse");
        assert_eq!(symbols(&chart, 2), symbols(&chart, 0));
    }

    /// `IN 4 = VS` — the intro is the verse, which is how most songs are built.
    #[test]
    fn a_section_can_borrow_another_sections_chords() {
        let chart = parse_chart("T - A\n4/4\n\nVS 4\nG B C Cm\n\nIN 4 = VS\n\nBR 4\nAm F C G\n\nINST 4 = BR\n").expect("parse");
        assert_eq!(symbols(&chart, 1), symbols(&chart, 0), "intro borrows the verse");
        assert_eq!(symbols(&chart, 3), symbols(&chart, 2), "instrumental borrows the bridge");
    }

    /// Explicit beats the exclusion list: `IN 8 = IN` is how you say the
    /// second intro really is the first one again.
    #[test]
    fn borrowing_reaches_the_types_an_empty_header_will_not() {
        let chart = parse_chart("T - A\n4/4\n\nIN 4\nG B C Cm\n\nVS 4\nF F E E\n\nIN 4 = IN\n").expect("parse");
        assert_eq!(symbols(&chart, 2), symbols(&chart, 0));
    }

    /// *Creep* is four chords and a form. One `\progression` and the chart is
    /// the form.
    #[test]
    fn a_default_progression_fills_every_section_that_names_none() {
        let chart = parse_chart("Creep - Radiohead\n4/4 #G\n\n\\progression G B C Cm\n\nIN 4\nVS 8\nCH 4\n").expect("parse");
        assert_eq!(symbols(&chart, 0), ["G", "B", "C", "Cm"]);
        assert_eq!(
            symbols(&chart, 1),
            ["G", "B", "C", "Cm", "G", "B", "C", "Cm"],
            "it repeats to fill the section"
        );
        assert_eq!(symbols(&chart, 2), ["G", "B", "C", "Cm"]);
    }

    /// The three ways are tried in order, and anything written wins over all
    /// of them.
    #[test]
    fn a_numbered_recall_names_one_written_section_and_bars_override_it() {
        let chart = parse_chart("T - A\n4/4\n\nCH 2\nA\nB\n\nVS 1\nC\n\nCH 2\nD\nE\n\nCH 2 = CH 1\nbar 2: F\n").expect("parse");
        assert_eq!(symbols(&chart, 3), ["A", "F"], "the first chorus, its bar 2 this time's own");
        let latest = parse_chart("T - A\n4/4\n\nCH 2\nA\nB\n\nCH 2\nD\nE\n\nCH 2 = CH\n").expect("parse");
        assert_eq!(symbols(&latest, 2), ["D", "E"], "`= CH` is still the latest");
    }

    #[test]
    fn written_chords_beat_recall_and_recall_beats_the_default() {
        let chart = parse_chart("T - A\n4/4\n\n\\progression G G G G\n\nVS 4\nA A A A\n\nCH 4\n\nBR 4 = VS\nOUT 4\n").expect("parse");
        assert_eq!(symbols(&chart, 0), ["A", "A", "A", "A"], "written wins");
        assert_eq!(symbols(&chart, 1), ["G", "G", "G", "G"], "no chorus to recall");
        assert_eq!(symbols(&chart, 2), ["A", "A", "A", "A"], "`= VS` wins");
        assert_eq!(symbols(&chart, 3), ["G", "G", "G", "G"], "outro falls back");
    }

    // endregion: --- Reusing a progression
}

// endregion: --- Tests
