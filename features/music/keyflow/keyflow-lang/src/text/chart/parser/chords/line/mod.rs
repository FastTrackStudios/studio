//! One chord line into measures: the token loop.

mod marks;
mod rhythm;

use crate::text::chart::cues::TextCue;
use crate::text::chart::dynamics::DynamicMarking;
use crate::text::chart::melody::Melody;
use crate::text::chart::parser::ChartParser;
use crate::text::chart::parser::chords::groups::{beats_to_lily_suffix, expand_chord_groups};
use crate::text::chart::parser::chords::tokens::tokenize_with_spans;
use crate::text::chart::types::{ChordInstance, Measure, RhythmElement};
use crate::text::chord::{ChordRhythm, NotationSystem};
use crate::text::key::Key;
use crate::text::parsing::TextSpan;
use crate::text::rests;
use crate::text::sections::SectionType;
use crate::text::time::{AbsolutePosition, MusicalDuration, MusicalPosition, MusicalPositionExt, TimeSignature, TimeSignatureExt};
use chord_chart::chart::{Placement, RepeatMark, StaffText};

/// The token loop's working state: the bars finished so far, the one being
/// filled, and the flags that decide where the next token lands. Every
/// kind of token is handled against it — here, in `marks` or in `rhythm`.
struct LineState {
    /// The meter in force; a one-shot `!T` changes it for a single bar.
    time_sig: TimeSignature,
    beats_per_measure: f64,
    measures: Vec<Measure>,
    current_measure: Measure,
    current_measure_beats: f64,
    /// Track if we just processed a | separator
    just_processed_separator: bool,
    /// Track if current measure was created by |
    measure_was_created_by_separator: bool,
    /// Track if current measure has chords with slash rhythm
    measure_has_slash_rhythm: bool,
    /// Track for slash accumulation (consecutive slashes accumulate)
    last_token_was_slash: bool,
    pending_start_repeat: bool,
}

impl LineState {
    /// `melody` in the bar being read. When a chord just filled its bar and
    /// nothing opened another, that is the bar before; after a barline it
    /// never is (`C | m{ … }`).
    fn sing(&mut self, melody: Melody) {
        let empty = self.current_measure.chords.is_empty() && self.current_measure.rhythm_elements.is_empty();
        let filled = empty && !self.measure_was_created_by_separator;
        match self.measures.last_mut().filter(|_| filled) {
            Some(last) => last.melodies.push(melody),
            None => {
                self.current_measure.melodies.push(melody);
                // A bar of notes alone owns its `|:` too.
                self.pending_start_repeat = false;
            }
        }
    }
}

/// How deep a line's blocks, and the cells in them, may be read.
const MOST_BLOCKS_DEEP: usize = 12;

impl<'a> ChartParser<'a> {
    pub(in crate::text::chart::parser) fn parse_chord_line_inner(
        &mut self,
        line: &str,
        section_type: &SectionType,
        section_measure_count: Option<usize>,
        line_byte_offset: usize,
        default_chord_length: Option<(ChordRhythm, MusicalDuration)>,
        default_melody_duration: Option<String>,
        default_melody_octave: Option<u8>,
    ) -> Result<Vec<Measure>, String> {
        // `\alias a << <a> >>` is itself inside itself, for ever.
        if self.blocks_deep >= MOST_BLOCKS_DEEP {
            return Err(format!("its `<< … >>` blocks are more than {MOST_BLOCKS_DEEP} deep"));
        }
        self.blocks_deep += 1;
        let read = self.parse_chord_line_once(
            line,
            section_type,
            section_measure_count,
            line_byte_offset,
            default_chord_length,
            default_melody_duration,
            default_melody_octave,
        );
        self.blocks_deep -= 1;
        read
    }

    fn parse_chord_line_once(
        &mut self,
        line: &str,
        section_type: &SectionType,
        section_measure_count: Option<usize>,
        line_byte_offset: usize,
        default_chord_length: Option<(ChordRhythm, MusicalDuration)>,
        mut default_melody_duration: Option<String>,
        default_melody_octave: Option<u8>,
    ) -> Result<Vec<Measure>, String> {
        use crate::text::chart::types::TempoChange;
        use chord_chart::chart::Pace;
        use chord_chart::chart::commands::Command;

        let time_sig = self.time_signature.unwrap_or(TimeSignature::common_time());
        let beats_per_measure = time_sig.numerator as f64;

        // Check for repeat syntax at the end of the line (e.g., "6 5 4 4 x4")
        let (line_to_parse, repeat_count) = Self::extract_repeat_syntax(line);

        // Byte offset of `line_to_parse` within the original `line` (always 0
        // unless `extract_repeat_syntax` trimmed a prefix). Combined with the
        // outer offset, this lets every emitted token span be expressed in the
        // original document's byte coordinates.
        let trim_offset = (line_to_parse.as_ptr() as usize).saturating_sub(line.as_ptr() as usize);
        let outer_offset = line_byte_offset + trim_offset;

        // The text the bars are read from, before anything rewrites it:
        // when nothing does, each bar's tokens are its text in the line.
        let as_written = line_to_parse;
        let line_to_parse = self.expand_aliases_in_line(line_to_parse);

        let trimmed_parallel = line_to_parse.trim();
        if (trimmed_parallel.starts_with("<<") && trimmed_parallel.ends_with(">>"))
            || (line_to_parse.contains("<<")
                && line_to_parse.contains(">>")
                && (!(line_to_parse.contains("|:") || line_to_parse.contains(":|")) || Self::blocks_are_bars(&line_to_parse)))
        {
            // Its bars' text is found by its cells (`bar_cells`), not here,
            // but when a cell holds more bars than one.
            let written = line_to_parse == as_written;
            let own = |bars: Vec<Measure>| {
                let once = bars.iter().filter(|bar| bar.plays_back.is_none()).count();
                let more = written && crate::text::chart::parser::bar_cells(as_written).len() < once;
                if more { bars } else { without_spans(bars) }
            };
            return self
                .parse_parallel_chord_line(
                    &line_to_parse,
                    repeat_count,
                    section_type,
                    section_measure_count,
                    outer_offset,
                    default_chord_length,
                    default_melody_duration,
                    default_melody_octave,
                )
                .map(own);
        }

        // A melody's own barlines (`m{ C:51 | D:51 }`) split nothing off, and
        // reading the line by its cells would come back here with it for ever.
        let has_cells = |line: &str| {
            let cells = Self::split_top_level_measures_spanned(line);
            line.contains('|') && !cells.is_empty() && cells.iter().all(|(_, cell)| cell.trim() != line.trim())
        };
        if default_chord_length.is_some() && has_cells(&line_to_parse) {
            let bars = self.parse_barred_line_with_default_chord_length(
                &line_to_parse,
                section_type,
                section_measure_count,
                outer_offset,
                default_chord_length,
                default_melody_duration,
                default_melody_octave,
            )?;
            let meter = self.last_meter(&bars);
            return self.played_again(without_spans(bars), repeat_count, meter, section_type, section_measure_count);
        }

        let line_to_parse = Self::normalize_parallel_container_syntax(&line_to_parse);
        let line_to_parse = Self::normalize_repeat_barlines(&line_to_parse);
        let line_to_parse = line_to_parse.replace("m {", "m{");

        // Preprocess: Expand `()` rhythm groups into explicit per-chord lily
        // durations (e.g. `(C G)` → `C_2 G_2`, `(D Em G)` → `D_2t Em_2t G_2t`).
        // Identity for lines with no group, so spans/tokens are unchanged there.
        let line_to_parse = expand_chord_groups(&line_to_parse, time_sig)?;

        // Preprocess: Calculate automatic durations for chords between measure separators
        // If chords are between | separators, split the measure evenly
        // e.g., "| G C |" → "G_2 C_2", "G C | D" → "G_2 C_2 D_1"
        let line_with_auto_durations =
            Self::apply_auto_durations_between_separators(&line_to_parse, beats_per_measure, time_sig.denominator);

        let line_with_auto_token_spans = tokenize_with_spans(&line_with_auto_durations);
        let tokens_str: Vec<&str> = line_with_auto_token_spans
            .iter()
            .map(|span| &line_with_auto_durations[span.as_range()])
            .collect();

        // Byte spans of each whitespace-separated token in the *pre-auto-duration* line.
        // `apply_auto_durations_between_separators` only appends `_N` suffixes to existing
        // tokens (it does not add, remove, or reorder them), so token-index 1:1 mapping
        // back to `line_to_parse` is safe for the non-parallel path. Spans are
        // line-relative; line/column resolution to the original document is the caller's
        // responsibility.
        let original_token_spans: Vec<TextSpan> = tokenize_with_spans(&line_to_parse)
            .into_iter()
            .map(|s| TextSpan::new(s.start + outer_offset, s.len))
            .collect();
        // Each with the bar it was read in: one with no chord after it is that bar's.
        let mut pending_cues: Vec<(usize, TextCue)> = Vec::new();
        // How far into the line its cues have been read: two of one group
        // are two cues.
        let mut cues_read = 0;
        // Text written after a full bar and before the next chord opens the
        // next bar. It waits here, with the bar count it was written at,
        // until that bar has been started.
        let mut pending_staff_text: Vec<(StaffText, usize)> = Vec::new();
        let mut pending_dynamics: Vec<(usize, DynamicMarking)> = Vec::new();
        let mut pending_stop: Option<Command> = None;
        let mut in_melody_block = false; // Track if we're inside a m{...} block
        let mut melody_search_offset = 0usize; // Cursor for finding successive m{ blocks in line_to_parse
        let mut line_melody_octave = default_melody_octave;
        // Track last chord for dot repeat; one bar of a `<< >>` line starts
        // from the bar before it in that line.
        let mut last_chord: Option<ChordInstance> = self
            .in_parallel_part
            .then(|| self.carried_measure.as_ref()?.chords.last().cloned())
            .flatten();
        let mut chord_length_override: Option<(ChordRhythm, MusicalDuration)> = default_chord_length.clone();
        // The declared default (`\duration`), which a written note value
        // only overrides until the barline.
        let mut declared_chord_length: Option<(ChordRhythm, MusicalDuration)> = default_chord_length;
        let mut skip_next_token = false;
        // Number of upcoming tokens to skip — used by multi-token annotations
        // like `dyn <level> [above]` and `hairpin <dir> <span> [above]` that
        // are consumed in one place but span several tokens.
        let mut skip_tokens: usize = 0;
        // One-shot meter change (`!T2/4`): apply the new meter to exactly the
        // next measure, then revert to the prevailing meter. `oneshot_revert`
        // holds the (time_sig, beats_per_measure) to restore; the revert fires
        // once `measures.len()` passes `oneshot_measure_idx` — i.e. the moment
        // the one-shot measure has been pushed.
        let mut oneshot_revert: Option<(TimeSignature, f64)> = None;
        let mut oneshot_measure_idx: usize = 0;

        // Notation system for this line, used to disambiguate `b<digit>` roots
        // (note B vs flat degree). Line wins, then the chart parsed so far.
        let chord_system = self.resolve_notation_system(&tokens_str);
        // Contribute this line's decisive tokens to the chart-wide tally so
        // later ambiguous lines can fall back to it.
        self.record_line_system_votes(&tokens_str);

        // Which bar each token went into (`TokenMark`), so each bar knows
        // its text in the line.
        let mut marks: Vec<TokenMark> = Vec::with_capacity(tokens_str.len());
        let mut st = LineState {
            time_sig,
            beats_per_measure,
            measures: Vec::new(),
            current_measure: Self::fresh_measure(time_sig),
            current_measure_beats: 0.0,
            just_processed_separator: false,
            measure_was_created_by_separator: false,
            measure_has_slash_rhythm: false,
            last_token_was_slash: false,
            pending_start_repeat: false,
        };

        for (token_idx, token_str) in tokens_str.iter().enumerate() {
            // A mark after a full bar and before a new chord is that chord's
            // (`C / / / / dyn f G`).
            let mark = match token_str.trim_start_matches('\\') {
                "dyn" | "dynamic" => Some(1),
                "hairpin" => Some(2),
                _ => Pace::read(&tokens_str[token_idx..]).map(|(_, words)| words - 1),
            };
            if let Some(more) = mark
                && skip_tokens == 0
                && !skip_next_token
                && !in_melody_block
                && st.current_measure_beats > st.beats_per_measure - 0.001
                && opens_a_bar(tokens_str.get(token_idx + 1 + more..).unwrap_or_default())
            {
                Self::close_bar(&mut st);
            }
            if let Some(last) = marks.last_mut() {
                last.close(st.measures.len(), st.current_measure_beats);
            }
            marks.push(TokenMark::open(st.measures.len()));
            // Text waiting for the bar after a full one: once that bar has
            // begun, the text opens it.
            if pending_staff_text
                .first()
                .is_some_and(|(_, written_at)| st.measures.len() > *written_at)
            {
                for (text, _) in pending_staff_text.drain(..) {
                    st.current_measure.staff_text.push(text);
                }
            }
            if skip_tokens > 0 {
                skip_tokens -= 1;
                continue;
            }
            if skip_next_token {
                skip_next_token = false;
                continue;
            }

            // Once a one-shot meter measure has been pushed, restore the
            // prevailing meter. The freshly started measure was stamped with the
            // one-shot meter when it was created; correct it (it has no content
            // yet) so following chords land in the reverted time signature.
            // A chord alone fills its bar until a slash after it says how long
            // it is (`G#m / D /`): that slash is still the bar's.
            let still_its_last_chord = token_str.starts_with('/') && !st.last_token_was_slash;
            if let Some((revert_ts, revert_bpm)) = oneshot_revert
                && st.measures.len() > oneshot_measure_idx
                && !still_its_last_chord
            {
                st.time_sig = revert_ts;
                st.beats_per_measure = revert_bpm;
                st.current_measure.time_signature = (st.time_sig.numerator as u8, st.time_sig.denominator as u8);
                oneshot_revert = None;
            }

            // Floating suspension figure (`4-3`, `2-3`, `3`, `2`): the prior
            // chord keeps sounding; record the figure at the current beat and
            // let following slash groups extend the held chord. Consumes no
            // beats of its own and never counts as rhythm.
            if let Some(figure) = Self::parse_bare_suspension_figure(token_str) {
                Self::place_floating_suspension(&mut st, &figure, &tokens_str, token_idx, &mut skip_next_token);
                continue;
            }

            // Floating slash-bass (`/D`): inherit the previous chord's root as
            // `<root>/D` for harmony, but display the token verbatim. Rewrite
            // to the synthetic chord token here and route it through normal
            // chord parsing below; the original `/D` becomes the display text.
            let synth_slash_bass: Option<String> = Self::parse_floating_slash_bass(token_str)
                .zip(Self::previous_chord_root(&st.current_measure, &st.measures))
                .map(|(bass, root)| format!("{root}/{bass}"));
            let (effective_token, display_override): (&str, Option<String>) = match &synth_slash_bass {
                Some(synth) => (synth.as_str(), Some((*token_str).to_string())),
                None => (token_str, None),
            };

            // Inline classical dynamic / hairpin: zero-duration annotations that
            // must NOT consume measure beats. Without this they fall through to
            // chord parsing and inflate the measure count (e.g. `dyn mp C#m //.`
            // would parse as two measures). Mirrors the standalone-line forms
            // `parse_classical_dynamic_line` / `parse_hairpin_line`.
            if matches!(token_str.trim_start_matches('\\'), "dyn" | "dynamic") {
                skip_tokens = Self::inline_dynamic(&mut st, &tokens_str, token_idx);
                continue;
            }

            if token_str.trim_start_matches('\\') == "hairpin" {
                skip_tokens = Self::inline_hairpin(&mut st, &tokens_str, token_idx);
                continue;
            }

            if let Some((pace, read)) = Pace::read(&tokens_str[token_idx..]) {
                skip_tokens = read - 1;
                st.current_measure.pace.push(pace);
                continue;
            }

            if *token_str == "\\octave" {
                if let Some(next) = tokens_str.get(token_idx + 1) {
                    line_melody_octave = next.parse::<u8>().ok().or(line_melody_octave);
                    skip_next_token = true;
                }
                continue;
            }

            if *token_str == "\\ChordLength" || *token_str == "\\duration" || *token_str == "\\Duration" {
                if let Some(next) = tokens_str.get(token_idx + 1) {
                    chord_length_override = Self::parse_chord_length_value(next, st.time_sig);
                    declared_chord_length = chord_length_override.clone();
                    if *token_str == "\\duration" || *token_str == "\\Duration" {
                        default_melody_duration = Some(next.to_string());
                    }
                    skip_next_token = true;
                }
                continue;
            }

            // `%%`: the last two bars again, under one sign.
            if let Some((bars, times)) = Self::parse_bars_repeat(token_str) {
                self.push_bars_repeat(&mut st, bars, times);
                let first = st.measures.len().saturating_sub(bars * times);
                attach(&mut st, first, &mut pending_cues, &mut pending_dynamics);
                continue;
            }

            // `%` is the simile mark: one more measure of what the last one
            // was. `%3` is three of them — `%` on its own is `%1`.
            if let Some(repeats) = Self::parse_measure_repeat(token_str) {
                self.push_simile(&mut st, repeats);
                let first = st.measures.len().saturating_sub(repeats);
                attach(&mut st, first, &mut pending_cues, &mut pending_dynamics);
                continue;
            }

            // `R1*4`: four bars of rest, drawn as one.
            if let Some(bars) = rests::parse_rest_run(token_str) {
                self.push_rest_run(&mut st, bars);
                let first = st.measures.len().saturating_sub(bars);
                attach(&mut st, first, &mut pending_cues, &mut pending_dynamics);
                continue;
            }

            if let Some((text, placement)) = Self::parse_quoted_text_token(token_str) {
                Self::place_staff_text(&mut st, text, placement, &tokens_str, token_idx, &mut pending_staff_text);
                continue;
            }

            let token_for_barline = token_str.split_once('_').map_or(*token_str, |(base, _)| base);
            if token_for_barline.starts_with("|{") && token_for_barline.ends_with('}') {
                Self::finalize_measure_for_separator(&mut st.measures, &st.current_measure, st.measure_was_created_by_separator);
                st.current_measure = Self::fresh_measure(st.time_sig);
                st.current_measure_beats = 0.0;
                st.just_processed_separator = true;
                st.measure_was_created_by_separator = true;
                st.measure_has_slash_rhythm = false;
                continue;
            }

            // A break is the bar's that comes after it.
            if let Some(starts) = crate::text::breaks::parse_break(token_str) {
                st.current_measure.starts = Some(starts);
                continue;
            }

            // So is a barline, which closes that bar.
            if let Some(line) = crate::text::barlines::parse_barline(token_str) {
                st.current_measure.end_barline = line;
                continue;
            }

            // Check for a command keyword (e.g. `\\fermata`, `\\accent`).
            // Commands are applied to the PREVIOUS chord.
            if token_str.starts_with('\\') && display_override.is_none() {
                if *token_str == "\\octave" {
                    skip_next_token = true;
                    continue;
                }

                if let Some(cmd) = Command::parse_slash(token_str) {
                    Self::apply_command(&mut st, cmd);
                    continue;
                }
            }

            // Slash runs are rhythm, not keywords: `/`, `//`, `//.`. They used
            // to share the branch above, back when a command was also written
            // with a leading slash — splitting the two is the whole reason
            // commands moved to a backslash.
            if token_str.starts_with('/') && display_override.is_none() && self.apply_slash_run(&mut st, token_str) {
                continue;
            }

            // Reset slash tracking for non-slash tokens
            st.last_token_was_slash = false;

            // Check for tie symbol (~)
            // The tie connects the previous chord's duration to the following duration.
            // Example: "C // ~ /" = C with 2 beats + 1 beat = 3 beats total
            if *token_str == "~" {
                Self::mark_tie(&mut st);
                continue;
            }

            // Check for slashes following a tie: these should ADD to the previous chord's duration
            // Check if the previous token was a tie (we handle this by checking rhythm flags)
            // Since we can't easily look back at previous tokens, we check the chord's tied flag
            if token_str.chars().all(|c| c == '/') && !token_str.is_empty() && Self::extend_tied_chord(&mut st, token_str) {
                continue;
            }
            // If not a tied chord, fall through to normal slash handling below

            // Check for melody variable reference (e.g., "$mainRiff").
            //
            // If the previous chord auto-completed the measure (whole-note,
            // half-note that filled remaining beats, etc.), `current_measure`
            // is empty here; attach the recalled melody to the most recently
            // pushed measure instead. Mirrors the inline `m{...}` branch.
            if let Some(var_name) = token_str.strip_prefix('$') {
                if let Some(melody) = self.melody_variables.get(var_name).cloned() {
                    st.sing(melody);
                } else {
                    tracing::warn!("Unknown melody variable '{}'", var_name);
                }
                continue;
            }

            // Check for inline melody block (e.g., "m{ C_8 D_8 E_4 }")
            if token_str.starts_with("m{") {
                in_melody_block = true;
                // Find the full melody block in the original line (advancing cursor for successive blocks)
                if let Some(m_pos) = line_to_parse[melody_search_offset..].find("m{") {
                    let abs_pos = melody_search_offset + m_pos;
                    let melody_start = &line_to_parse[abs_pos..];
                    // Find the closing brace
                    if let Some(close_pos) = melody_start.find('}') {
                        let melody_str = &melody_start[..close_pos + 1];
                        // Advance cursor past this melody block for next search
                        melody_search_offset = abs_pos + close_pos + 1;
                        match Melody::parse_block_with_defaults(melody_str, default_melody_duration.as_deref(), line_melody_octave) {
                            Ok((name, melody)) => {
                                if let Some(var_name) = name {
                                    // Store as a variable
                                    self.melody_variables.set(var_name, melody.clone());
                                }
                                st.sing(melody);
                            }
                            Err(e) => {
                                tracing::warn!("Failed to parse inline melody '{}': {}", melody_str, e);
                            }
                        }
                    }
                }
                // Check if this token contains the closing brace (e.g., "m{C_4}")
                if token_str.contains('}') {
                    in_melody_block = false;
                }
                continue;
            }

            // Skip tokens that are inside a melody block
            if in_melody_block {
                // Check if this token ends the melody block
                if token_str.contains('}') {
                    in_melody_block = false;
                }
                continue;
            }

            if *token_str == "@repeat-start" {
                Self::marks_to_last_bar(&mut st);
                // Words that open the line are the repeat's first bar's.
                let opens = st.measures.is_empty() && st.current_measure.volta_start.is_none() && !Self::has_music(&st.current_measure);
                let words = opens.then(|| std::mem::replace(&mut st.current_measure, Self::fresh_measure(st.time_sig)));
                Self::finalize_measure_for_separator(&mut st.measures, &st.current_measure, false);
                Self::open_bar(&mut st);
                if let Some(mut words) = words {
                    Self::move_marks(&mut words, &mut st.current_measure);
                }
                st.current_measure.start_repeat = RepeatMark::Forward;
                st.pending_start_repeat = true;
                st.current_measure_beats = 0.0;
                st.just_processed_separator = true;
                st.measure_was_created_by_separator = true;
                st.measure_has_slash_rhythm = false;
                continue;
            }

            if let Some(passes) = token_str.strip_prefix("@repeat-end") {
                Self::close_repeat(&mut st, passes);
                continue;
            }

            // Check for inline text cue (e.g., "@keys", "synth", "here" followed by closing quote logic)
            if token_str.starts_with('@') {
                // Start of an inline cue - collect tokens until we find the closing quote
                // For simplicity, assume the cue is in format: @group "text in quotes"
                // We need to look ahead and collect the full cue string
                // For now, we'll handle this by reconstructing the cue from remaining tokens

                // Find the cue in the original line starting from this position
                if let Some(at_pos) = line_to_parse[cues_read..].find(token_str) {
                    let cue_start = &line_to_parse[cues_read + at_pos..];
                    // Its words are the next in quotes, with no chord between
                    // (`@drums C F "Hold"` is no cue).
                    let said = tokens_str[token_idx..].iter().position(|next| next.contains('"')).unwrap_or(0);
                    let mut group = &tokens_str[token_idx + 1..][..said.saturating_sub(1)];
                    // A number right before them is the group's (`@sax 2 "Solo"`).
                    if let [name @ .., number] = group
                        && number.bytes().all(|b| b.is_ascii_digit())
                    {
                        group = name;
                    }
                    if !group.iter().any(|word| is_chord(word))
                        && let Some(quote_start) = cue_start.find('"')
                        && let Some(quote_end) = cue_start[quote_start + 1..].find('"')
                    {
                        let cue_str = &cue_start[..quote_start + 1 + quote_end + 1];
                        if let Ok(cue) = TextCue::parse(cue_str) {
                            pending_cues.push((st.measures.len(), cue));
                            // Its words are the cue's, not staff text too:
                            // the group's (`@lead gtr "solo"`) and those said.
                            skip_tokens = said;
                        }
                        cues_read += at_pos + cue_str.len();
                    } else {
                        cues_read += at_pos + token_str.len();
                        self.skipped.push((*token_str).to_string());
                    }
                }
                continue;
            }

            // Check for inline dynamic marking (e.g., "<Build>", "<Down>", "<Hit>:3")
            if token_str.starts_with('<') && token_str.contains('>') {
                if let Ok(dynamic) = DynamicMarking::parse(token_str) {
                    pending_dynamics.push((st.measures.len(), dynamic));
                }
                continue;
            }

            // Check for stop sign tokens (e.g., "!STOP", "!STOPGROOVE")
            // Position depends on context:
            //   !STOP C  → Stop (before) on C — "stop, then hit C"
            //   C !STOP  → StopAfter on C — "hit C, then stop"
            if let Some(stop_cmd) = Command::parse_stop_token(token_str) {
                Self::place_stop(&mut st, stop_cmd, &mut pending_stop);
                continue;
            }

            // Check for tempo change (e.g., "->140bpm", "->120")
            if token_str.starts_with("->") {
                if let Some(new_tempo) = TempoChange::parse_syntax(token_str) {
                    // Record the tempo change, at its beat and thousandths of it
                    let place = (st.current_measure_beats * 1000.0).round() as i32;
                    let (beat, thousandths) = (place / 1000, place % 1000);
                    let position = AbsolutePosition::new(
                        MusicalPosition::try_new(st.measures.len() as i32, beat, thousandths).unwrap_or_else(|_| MusicalPosition::start()),
                        self.sections.len(),
                    );
                    // From the tempo in force: the last change's, else the
                    // header's. The chart's own tempo stays the header's (it
                    // was set to each change, so it ended as the last one,
                    // and a chart written back opened at that tempo).
                    let from = self.tempo_changes.last().map(|change| change.to_tempo).or_else(|| self.tempo);
                    let tempo_change = TempoChange::new(position, from, new_tempo, self.sections.len());
                    self.tempo_changes.push(tempo_change);
                }
                continue;
            }

            if let Some(volta) = Self::parse_volta_token(token_str) {
                st.current_measure.volta_start = Some(volta);
                continue;
            }

            // `!T1/4 pickup G_4`: the bar is as long as its meter says and isn't
            // counted; the page shows the meter after it.
            if *token_str == "pickup" {
                let meter = oneshot_revert.as_ref().map_or(st.time_sig, |(meter, _)| *meter);
                st.current_measure.pickup = Some((meter.numerator as u8, meter.denominator as u8));
                continue;
            }

            // Check for measure separator (|)
            // This forces a measure boundary regardless of beat count
            if *token_str == "|" {
                // Finalize current measure if it has chords, or if it was created by a previous separator
                // (This allows multiple | in a row to create empty measures)
                // But don't push auto-created empty measures (created when a measure fills up)
                Self::marks_to_last_bar(&mut st);
                Self::finalize_measure_for_separator(&mut st.measures, &st.current_measure, st.measure_was_created_by_separator);
                // Always start a new measure after |
                Self::open_bar(&mut st);
                st.current_measure_beats = 0.0;
                st.just_processed_separator = true; // Mark that we just processed a separator
                st.measure_was_created_by_separator = true; // Mark that this measure was created by |
                st.measure_has_slash_rhythm = false; // Reset for new measure
                continue;
            }

            // Check for inline time signature change (e.g., "T6/8", "T3/4").
            // The leading `T` (Time) is required so meter changes never collide
            // with number/Nashville slash chords like `4/6`. Bare fractions are
            // only honored on the header line (see parse_metadata_line).
            //
            // A `!` prefix (`!T2/4`) makes it one-shot: the meter applies to the
            // single next measure, then reverts to the prevailing meter — the
            // same "one-time" sigil used for durations.
            let oneshot = token_str.starts_with("!T");
            let ts_token: &str = token_str.strip_prefix('!').unwrap_or(token_str);
            if let Some(ts_body) = ts_token.strip_prefix('T')
                && ts_body.contains('/')
                && let Some((num, den)) = Self::parse_time_signature(ts_body)
            {
                // Finalize the current measure before the time sig change
                if !st.current_measure.chords.is_empty() {
                    st.measures.push(st.current_measure.clone());
                    st.current_measure = Self::fresh_measure(st.time_sig);
                    st.current_measure_beats = 0.0;
                }

                if oneshot {
                    // Remember what to restore once this single measure
                    // is pushed. Leave self.time_signature untouched so
                    // the prevailing meter still governs later lines.
                    oneshot_revert = Some((st.time_sig, st.beats_per_measure));
                    oneshot_measure_idx = st.measures.len();
                } else {
                    // Persistent change: subsequent measures keep this.
                    self.time_signature = Some(TimeSignature::new(num as u32, den as u32));
                }

                st.time_sig = TimeSignature::new(num as u32, den as u32);
                st.current_measure.time_signature = (num, den);
                st.beats_per_measure = num as f64;
                continue;
            }

            // Check for key change - should be ONLY a key signature (short token like "#G", "bBb")
            // Not a chord like "bbmaj7" or "g7"
            if super::auto_duration::looks_like_key(token_str)
                && let Ok(new_key) = Key::parse(token_str)
            {
                self.record_key_change(&st, new_key);
                continue;
            }

            // A bare `r` or `s` is a bar of rest or space, the way a bare
            // chord is a bar of chord (or the carried chord length, when one
            // is in force). Slashes after it give it its length instead —
            // `r //` rests two beats. It is rewritten to the lily form the
            // rest and space parsing below reads; the written text stays the
            // element's original token.
            let mut written_token = token_str.to_string();
            // `N.C.` is a rest as long as the chord it stands in place of,
            // with the words over it.
            let no_chord = rests::no_chord(token_str);
            let token_str = no_chord.as_deref().unwrap_or(token_str);
            if no_chord.is_some() {
                written_token = token_str.to_owned();
            }
            let bare_rest_token = if matches!(token_str, "r" | "s") {
                let slashes = tokens_str.get(token_idx + 1).copied().filter(|t| {
                    let run = t.trim_end_matches('.');
                    !run.is_empty() && run.chars().all(|c| c == '/') && t.len() - run.len() <= 1
                });
                let beats = if let Some(slashes) = slashes {
                    skip_next_token = true;
                    written_token = format!("{token_str} {slashes}");
                    let run = slashes.trim_end_matches('.').len() as f64;
                    if slashes.ends_with('.') { run * 1.5 } else { run }
                } else {
                    chord_length_override
                        .as_ref()
                        .map_or(st.beats_per_measure, |(_, duration)| duration.to_beats(st.time_sig))
                };
                let length = beats_to_lily_suffix(beats, st.time_sig)
                    .unwrap_or_else(|| format!("_{}*{}", st.time_sig.denominator, st.time_sig.numerator));
                Some(format!("{token_str}{length}"))
            } else {
                None
            };
            let rest_token: &str = bare_rest_token.as_deref().unwrap_or(token_str);

            // Check for standalone rest token (r4, r8, r8t, r4t, r2, etc.)
            // These don't have a chord symbol but should be stored as rhythm elements
            if self.place_rest(&mut st, rest_token, &written_token) {
                let bar = last_written(&st);
                attach(&mut st, bar, &mut pending_cues, &mut pending_dynamics);
                if no_chord.is_some() {
                    Self::name_no_chord(&mut st);
                }
                continue;
            }

            // Check for standalone space token (s1, s2, s4, s8, etc.)
            // These represent "invisible" duration - the measure will be filled with automatic slashes
            if self.place_space(&mut st, rest_token, &written_token) {
                let bar = last_written(&st);
                attach(&mut st, bar, &mut pending_cues, &mut pending_dynamics);
                continue;
            }

            // `.` repeats the last chord for as long as that chord lasted —
            // a direct repeat, not a measure one. `.3` is three of them.
            // (`apply_auto_durations` may have appended `_N`, hence `._4`.)
            if let Some(dot_repeats) = Self::parse_dot_repeat(token_str, chord_system) {
                self.place_dot_repeats(&mut st, dot_repeats, &last_chord);
                continue;
            }

            // Parse chord. Pass through the token's byte span in the original line
            // (line-relative) so diagnostics can point at real source positions.
            let token_span = original_token_spans.get(token_idx).copied();
            // In a degree-based context a bare `b<digit>` is a flat scale degree
            // (`b3` = ♭3) and a merged `17` is degree-1 + a 7th — not the note B
            // with a figured-bass/suspension figure. Skip the suffix extractors
            // so they don't strip the digit, and split `17` into `1:7`.
            // `^`-marked figured bass (`V^65`, `V^4-3`) is unambiguous in any
            // notation system, so strip it before the degree-specific handling.
            // An *inversion* figure (`V^65`) rewrites to a real inverted chord
            // (parse `V7`, then set the bass below); the original `V^65` is kept
            // for display. Other figures (`^4-3`) fall through to figured bass.
            let inversion_token;
            let (effective_token, inversion_apply) = match Self::extract_caret_inversion(effective_token) {
                Some((ct, display, _append_seventh, bass_thirds)) => {
                    inversion_token = ct;
                    (inversion_token.as_str(), Some((display, bass_thirds)))
                }
                None => (effective_token, None),
            };
            let (caret_token, caret_rows) = Self::extract_caret_figure(effective_token);
            let effective_token = caret_token.as_str();
            // A leading flat degree is a flat degree whatever the rest of
            // the line is written in. This used to be gated on the scope
            // already being `Degree`, so in a letters-majority chart `b3`
            // fell through to the suffix extractors below, which read the
            // `3` as a suspension figure and left `b` — engraving `C b3 F G`
            // as `C B F G`. Uppercase `B` is the note; lowercase `b` before
            // a digit is a flat.
            let (chord_token, figured_bass_rows, suspension_figure) = if Self::is_leading_flat_degree(effective_token)
                || (chord_system == NotationSystem::Degree && Self::is_merged_degree(effective_token))
            {
                (Self::split_merged_degree(effective_token), caret_rows, None)
            } else {
                let (fb_token, fb_rows) = Self::extract_figured_bass_suffix(effective_token);
                let (ct, susp) = Self::extract_suspension_suffix(&fb_token);
                (ct, caret_rows.or(fb_rows), susp)
            };
            match self.parse_chord_token(&chord_token, section_type, st.time_sig, token_span, chord_system) {
                Ok(mut chord) => {
                    if let Some(text) = &display_override {
                        chord.display_override = Some(text.clone());
                    }
                    // Realise a `^` inversion: set the slash bass to the chord
                    // tone (3rd/5th/7th above the root) so the chord resolves as
                    // a real inversion, while the chart keeps showing `V^65`.
                    if let Some(inversion) = &inversion_apply {
                        self.realise_caret_inversion(&mut chord, inversion);
                    }
                    let token_has_explicit_length = Self::token_has_explicit_chord_length(&chord_token);
                    // A rhythm-slash token immediately after this chord (`E/B /`)
                    // sets its duration explicitly, so the `\Duration` default
                    // must NOT pre-fill it — otherwise the slash would only add a
                    // continuation on top of the default instead of overriding it.
                    let slash_token_follows = tokens_str
                        .get(token_idx + 1)
                        .is_some_and(|t| !t.is_empty() && t.trim_end_matches('.').chars().all(|c| c == '/'));
                    // A written note value carries to the bare chords after it
                    // in the same bar (`C_8 D E F`), never across the barline:
                    // a bare chord that starts a bar means the whole bar (or
                    // the declared `\duration`), whatever the bar before it
                    // was written in. `D_2. G_4 G` is three bars' worth of
                    // music only if the last G is a whole bar.
                    let starts_a_bar = st.current_measure_beats < 0.001 || st.current_measure_beats > st.beats_per_measure - 0.001;
                    if starts_a_bar && !token_has_explicit_length {
                        chord_length_override = declared_chord_length.clone();
                    }
                    if let Some((rhythm, duration)) = &chord_length_override
                        && chord.rhythm == ChordRhythm::Default
                        && !token_has_explicit_length
                        && !slash_token_follows
                    {
                        chord.rhythm = rhythm.clone();
                        chord.duration = *duration;
                    }
                    if token_has_explicit_length && !chord_token.starts_with('!') && chord.rhythm != ChordRhythm::Default {
                        chord_length_override = Some((chord.rhythm.clone(), chord.duration));
                    }
                    let chord_beats = Self::make_room_for_chord(&mut st, &mut chord, &tokens_str, token_idx);

                    // Attach pending stop command to this chord
                    if let Some(stop_cmd) = pending_stop.take() {
                        chord.commands.push(stop_cmd);
                    }

                    if st.pending_start_repeat && st.current_measure.chords.is_empty() {
                        st.current_measure.start_repeat = RepeatMark::Forward;
                        st.pending_start_repeat = false;
                    }

                    // Another chord after it with no space between, or letters no
                    // chord has: only this one is read, and said so.
                    if crate::text::ide::run_together(token_str) || crate::text::ide::letters_left(token_str).is_some() {
                        self.skipped.push(token_str.to_string());
                    }

                    // Store as last chord for dot repeat
                    last_chord = Some(chord.clone());

                    // Add chord to both chords (for backward compat) and rhythm_elements
                    st.current_measure.rhythm_elements.push(RhythmElement::Chord(chord.clone()));
                    st.current_measure.chords.push(chord);

                    if let Some(rows) = figured_bass_rows {
                        Self::push_figured_bass_at_current_beat(&mut st.current_measure, &rows, Placement::Above, st.current_measure_beats);
                    }

                    // Attached suspension figure (`Eb2`, `F4-3`) anchors at the
                    // chord's own beat and hugs it as a superscript.
                    if let Some(figure) = &suspension_figure {
                        Self::push_suspension_at_current_beat(
                            &mut st.current_measure,
                            figure,
                            Placement::Above,
                            st.current_measure_beats,
                            false,
                        );
                    }

                    st.current_measure_beats += chord_beats;

                    // Attach pending cues to this measure if present
                    st.current_measure.text_cues.extend(pending_cues.drain(..).map(|(_, cue)| cue));

                    // Attach pending dynamic to this measure if present
                    st.current_measure
                        .dynamics
                        .extend(pending_dynamics.drain(..).map(|(_, dynamic)| dynamic));

                    // If we've completed exactly one measure, start a new one
                    // (but only if we didn't just process a separator)
                    // When we just processed a separator, we're already in a fresh measure,
                    // so we don't want to auto-create another one
                    if !st.just_processed_separator && (st.current_measure_beats - st.beats_per_measure).abs() < 0.001 {
                        // small epsilon for float comparison
                        st.measures.push(st.current_measure.clone());
                        st.current_measure = Measure::new();
                        st.current_measure.time_signature = (st.time_sig.numerator as u8, st.time_sig.denominator as u8);
                        st.current_measure_beats = 0.0;
                        st.measure_has_slash_rhythm = false; // Reset for new measure
                        // Auto-created measure, not by separator
                    }
                }
                // No music: left off the page, and said so (`ide::analyze`).
                Err(_) => self.skipped.push(token_str.to_string()),
            }
        }

        if let Some(last) = marks.last_mut() {
            last.close(st.measures.len(), st.current_measure_beats);
        }

        // A one-shot meter change still waiting for its measure when the line
        // ends is a bar of that meter with no new chord in it — `!T2/4` on a
        // line of its own is "one bar of 2/4", the breakdown bar of a
        // structure-only chart. Without this the bar was dropped and the
        // section fell back to the prevailing meter.
        let oneshot_bar_pending = oneshot_revert.is_some() && st.measures.len() == oneshot_measure_idx;

        // Text still waiting for its bar when the line ends: the music after
        // it never opened one (it was a mark, not a chord), so it stays on
        // the bar it was written after, at that bar's last beat.
        for (mut text, _) in pending_staff_text.drain(..) {
            text.beat = text.beat.max(st.current_measure_beats.ceil().max(1.0) as u8);
            st.current_measure.staff_text.push(text);
        }

        Self::marks_to_last_bar(&mut st);

        // A line of marks alone, with no music: the next line's.
        let here = &st.current_measure;
        let marked = !(pending_cues.is_empty()
            && pending_dynamics.is_empty()
            && here.classical_dynamics.is_empty()
            && here.hairpins.is_empty()
            && here.pace.is_empty());
        if marked && st.measures.is_empty() && !oneshot_bar_pending && !st.measure_was_created_by_separator && !Self::has_music(here) {
            let bar = &mut st.current_measure;
            bar.text_cues.extend(pending_cues.into_iter().map(|(_, cue)| cue));
            bar.dynamics.extend(pending_dynamics.into_iter().map(|(_, dynamic)| dynamic));
            // Between barlines, words are a bar (`| "Break" |`).
            if self.in_cell && !bar.staff_text.is_empty() {
                return Ok(vec![st.current_measure]);
            }
            self.loose_marks = Some(st.current_measure);
            return Ok(Vec::new());
        }

        // Add last measure if it has content
        // (If we just processed a separator, the empty measure was already pushed)
        if oneshot_bar_pending
            || !st.current_measure.chords.is_empty()
            || !st.current_measure.rhythm_elements.is_empty()
            || !st.current_measure.figured_bass.is_empty()
            || !st.current_measure.staff_text.is_empty()
            || !st.current_measure.text_cues.is_empty()
            || !st.current_measure.melodies.is_empty()
        {
            st.measures.push(st.current_measure);
        }

        // `C @drums "Fill"`: a cue no chord comes after.
        let bars = st.measures.len();
        for (bar, cue) in pending_cues {
            if let Some(measure) = st.measures.get_mut(bar.min(bars.saturating_sub(1))) {
                measure.text_cues.push(cue);
            }
        }
        for (bar, dynamic) in pending_dynamics {
            if let Some(measure) = st.measures.get_mut(bar.min(bars.saturating_sub(1))) {
                measure.dynamics.push(dynamic);
            }
        }

        // Each bar's text in the line, line-relative, when the line was read
        // as written; a bar a token spilled into has none of its own.
        // A line with barlines is read by its cells instead
        // (`tag_line_spans`): a token's bar there is what the barlines say.
        // Not when a cell holds more bars than one (`C % | G`).
        let cells = || crate::text::chart::parser::bar_cells(as_written).len();
        if line_to_parse == as_written && (!as_written.contains('|') || cells() < st.measures.len()) {
            let spans = bar_spans(&marks, &tokens_str, &original_token_spans, st.measures.len());
            for (measure, (span, why, own)) in st.measures.iter_mut().zip(spans) {
                measure.source_span = span.map(|(start, len)| TextSpan::with_location(start, len, 0, 0));
                measure.read_only = why;
                measure.own_part = own.map(|(start, len)| TextSpan::with_location(start, len, 0, 0));
            }
        }
        let last_meter = (st.time_sig, st.beats_per_measure);
        self.played_again(st.measures, repeat_count, last_meter, section_type, section_measure_count)
    }
}

/// Whether a word before a cue's quote is plainly music and not its group's
/// name (`@Bass gtr "…"`).
pub(in crate::text::chart::parser::chords) fn is_chord(word: &str) -> bool {
    if word.starts_with(['/', '%', '|', '\'']) || matches!(word, "N.C." | "NC") {
        return true;
    }
    let sharp = word.trim_start_matches(['b', '#']);
    let roman = ["VII", "VI", "IV", "V", "III", "II", "I", "vii", "vi", "iv", "v", "iii", "ii", "i"];
    let Some(rest) = sharp
        .strip_prefix(|c| matches!(c, 'A'..='G' | '1'..='7'))
        .or_else(|| roman.iter().find_map(|root| sharp.strip_prefix(root)))
    else {
        return false;
    };
    let qualities = ["maj", "min", "dim", "aug", "sus", "add", "alt", "m", "M"];
    let rest = qualities.iter().fold(rest.to_owned(), |rest, quality| rest.replace(quality, ""));
    rest.chars()
        .all(|c| c.is_ascii_digit() || matches!(c, 'A'..='G' | '#' | 'b' | '/' | '+' | '-' | '(' | ')' | '_' | '.'))
}

/// Whether the next music before a barline is a new chord or rest, not more
/// slashes.
fn opens_a_bar(after: &[&str]) -> bool {
    let rest = |word: &str| {
        word.strip_prefix(['r', 'R', 's'])
            .is_some_and(|length| length.is_empty() || length.starts_with(|c: char| c.is_ascii_digit() || c == '_'))
    };
    // A melody written after the slashes is that bar's.
    let tune = |word: &str| word.starts_with("m{") || word.starts_with('$');
    after
        .iter()
        // An accent (`>G`) is the chord's.
        .map(|word| word.trim_start_matches('>'))
        .take_while(|word| !word.starts_with('|') && !word.starts_with("@repeat"))
        .find(|word| tune(word) || word.starts_with('/') || rest(word) || (is_chord(word) && !word.contains("..")))
        .is_some_and(|word| !word.starts_with('/') && !tune(word))
}

/// The cues and words waiting for their music, on bar `bar` (the one being
/// written, when it isn't closed yet).
fn attach(st: &mut LineState, bar: usize, cues: &mut Vec<(usize, TextCue)>, dynamics: &mut Vec<(usize, DynamicMarking)>) {
    let measure = st.measures.get_mut(bar).unwrap_or(&mut st.current_measure);
    measure.text_cues.extend(cues.drain(..).map(|(_, cue)| cue));
    measure.dynamics.extend(dynamics.drain(..).map(|(_, dynamic)| dynamic));
}

/// The bar the last thing read went into: the one being written, or the last closed.
fn last_written(st: &LineState) -> usize {
    st.measures.len() - usize::from(st.current_measure.rhythm_elements.is_empty() && !st.measures.is_empty())
}

/// `measures` with no text of their own claimed.
fn without_spans(mut measures: Vec<Measure>) -> Vec<Measure> {
    for m in &mut measures {
        m.source_span = None;
    }
    measures
}

/// Which bar a token went into: the bars there were when it was read, and
/// after (and how far into the bar being filled it left things).
struct TokenMark {
    before: usize,
    after: usize,
    beats_after: f64,
}

impl TokenMark {
    const fn open(before: usize) -> Self {
        Self {
            before,
            after: before,
            beats_after: 0.0,
        }
    }

    fn close(&mut self, after: usize, beats_after: f64) {
        self.after = after;
        self.beats_after = beats_after;
    }
}

/// Each bar's text in its line, as `(start, len)` line-relative: from its
/// first token to its last. A barline belongs to no bar; `%` is the bar it
/// adds, and `%3`'s three bars share its text. A bar a token ran into from
/// the bar before (a chord pushed or held over the barline) has no text of
/// its own, and says so.
fn bar_spans(
    marks: &[TokenMark],
    tokens: &[&str],
    spans: &[TextSpan],
    bars: usize,
) -> Vec<(Option<(usize, usize)>, Option<String>, Option<(usize, usize)>)> {
    const SHARED: &str = "it shares a chord with the bar before it (a chord pushed or held over the barline)";
    let mut range: Vec<Option<(usize, usize)>> = vec![None; bars];
    let mut shared: Vec<bool> = vec![false; bars];
    let mut spilled = vec![false; bars];
    // A pushed chord opens the bar it pushes from and the parser takes it
    // back after: a token read then is marked as starting in a bar it
    // ended before. It is the bar it ended in.
    let marks: Vec<TokenMark> = marks
        .iter()
        .map(|m| TokenMark {
            before: m.before.min(m.after),
            after: m.after,
            beats_after: m.beats_after,
        })
        .collect();
    let marks = marks.as_slice();
    // The bar a run of such tokens went back to: the bar after it, which
    // the next of them would otherwise open on.
    let mut carried: Option<usize> = None;
    let mut in_melody = false;
    let is_barline = |token: &str| !token.is_empty() && token.chars().all(|c| matches!(c, '|' | ':'));
    for (index, ((mark, token), span)) in marks.iter().zip(tokens).zip(spans).enumerate() {
        if is_barline(token) {
            carried = None;
            continue;
        }
        let (s, e) = (span.start, span.start + span.len);
        if token.starts_with('%') {
            // `%N`: the last N bars it pushed are its, one text for all.
            let n = ChartParser::parse_bars_repeat(token)
                .map(|(bars, times)| bars * times)
                .or_else(|| ChartParser::parse_measure_repeat(token))
                .unwrap_or(1)
                .max(1);
            let first = mark.after.saturating_sub(n).max(mark.before);
            // What leads into it (`\dashedBar %`) is its text too.
            let start = range.get(first).copied().flatten().map_or(s, |(a, _)| a.min(s));
            for b in first..mark.after.min(bars) {
                range[b] = Some((start, e));
                shared[b] = n > 1;
            }
            continue;
        }
        if let Some(n) = rests::parse_rest_run(token) {
            // `R1*N`: its N bars have one text, what leads into it included.
            let first = mark.after.saturating_sub(n).max(mark.before);
            let start = range.get(first).copied().flatten().map_or(s, |(a, _)| a.min(s));
            for b in first..mark.after.min(bars) {
                range[b] = Some((start, e));
                shared[b] = true;
            }
            continue;
        }
        for b in mark.before + 1..mark.after.min(bars) {
            spilled[b] = true;
        }
        if mark.after > mark.before && mark.beats_after > 0.001 && mark.after < bars {
            spilled[mark.after] = true;
        }
        let mut own = mark.before;
        in_melody |= token.starts_with("m{");
        let sung = in_melody || token.starts_with('$');
        in_melody &= !token.ends_with('}');
        // What goes on with the chord before it (its slashes, `G ////`; a
        // tie, `Dm_8 ~`; a command, `\fermata`, `!STOP`; the notes sung over
        // it, `C m{ … }`) is that chord's bar's, even
        // when the chord filled the bar and so opened the next one: a token
        // that put nothing in the bar it opened on, after one that ended a
        // bar exactly.
        let continues = token.chars().all(|c| matches!(c, '/' | '.'))
            || *token == "~"
            || token.starts_with('\\')
            || sung
            || chord_chart::chart::commands::Command::parse_stop_token(token).is_some();
        let nothing = |mark: &TokenMark| mark.after == mark.before && mark.beats_after < 0.001;
        let added_nothing = nothing(mark);
        // As is anything written after it before the barline (`C "hey" | G`).
        let closes = added_nothing
            && marks
                .iter()
                .zip(tokens)
                .skip(index + 1)
                .find(|(mark, token)| is_barline(token) || !nothing(mark))
                .is_some_and(|(_, token)| is_barline(token));
        let ended_bar = index
            .checked_sub(1)
            .and_then(|i| marks.get(i))
            .is_some_and(|p| p.after == mark.before && p.after > p.before && p.beats_after < 0.001);
        if (continues && added_nothing || closes) && (ended_bar || carried == Some(mark.before)) {
            own = mark.before - 1;
            carried = Some(mark.before);
        } else {
            carried = None;
        }
        if own >= bars {
            continue;
        }
        range[own] = Some(match range[own] {
            Some((a, b)) => (a.min(s), b.max(e)),
            None => (s, e),
        });
    }
    // A bar a chord ran into from the bar before (held or pushed over the
    // barline) is joined to it; so are two whose texts overlap (a mark read
    // into the bar before). A `%3`'s bars share one text on purpose.
    let mut joined = spilled;
    for i in 1..bars {
        if let (Some((a, _)), Some((_, pb))) = (range[i], range[i - 1])
            && a < pb
            && !(shared[i] && range[i] == range[i - 1])
        {
            joined[i] = true;
        }
    }
    // Each run of joined bars is one text: every bar in it has the whole
    // run's text, which an edit writes out bar by bar (`commit`). A bar
    // with nothing written of its own anywhere in the run has none.
    let mut out: Vec<(Option<(usize, usize)>, Option<String>, Option<(usize, usize)>)> = range.iter().map(|r| (*r, None, None)).collect();
    let mut i = 0;
    while i < bars {
        let mut j = i + 1;
        while j < bars && joined[j] {
            j += 1;
        }
        if j - i > 1 {
            let whole = range[i..j].iter().flatten().fold(None, |acc: Option<(usize, usize)>, &(a, b)| {
                Some(acc.map_or((a, b), |(x, y)| (x.min(a), y.max(b))))
            });
            for (k, slot) in out[i..j].iter_mut().enumerate() {
                *slot = match whole {
                    Some(r) => (
                        Some(r),
                        None,
                        // Its own part: offset from the run's start, length.
                        range[i + k].map(|(a, b)| (a - r.0, b - a)),
                    ),
                    None => (None, Some(SHARED.to_owned()), None),
                };
            }
        }
        i = j;
    }
    out.into_iter()
        .map(|(r, why, own)| (r.map(|(a, b)| (a, b - a)), why, own))
        .collect()
}
