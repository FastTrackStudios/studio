//! Even split of the chords between `|` separators into explicit durations.

use super::tokens::tokenize_with_spans;
use crate::text::chart::parser::ChartParser;
use crate::text::key::Key;
use crate::text::rests;
use chord_chart::chart::Pace;

/// A token in a bar that takes no beats: a tempo (`->120`), a meter
/// (`T3/4`, `!T3/4`), an ending (`[1]`, `[1,2]`), a key (`#A`, `bEb`), and a
/// rest of whole bars (`R1*4`), which has its own length, and a tie to what
/// comes next (`~`). Given
/// a share of the bar it stole beats from the chords, and with a length
/// (`->120_2`) it stopped reading as what it was and was lost.
fn takes_no_beats(token: &str) -> bool {
    let meter = token.strip_prefix('!').unwrap_or(token).strip_prefix('T').is_some_and(|rest| {
        rest.split_once('/')
            .is_some_and(|(n, d)| !n.is_empty() && !d.is_empty() && n.chars().chain(d.chars()).all(|c| c.is_ascii_digit()))
    });
    let ending = token.starts_with('[') && token.ends_with(']');
    let key = looks_like_key(token) && Key::parse(token).is_ok();
    // `<Build>`, `<Hit>:3`: words over the bar.
    let words = token
        .strip_prefix('<')
        .is_some_and(|words| words.starts_with(char::is_alphabetic) && words.contains('>'));
    words
        || token == "~"
        || token == "pickup"
        || token.starts_with("->")
        || meter
        || ending
        || key
        || rests::parse_rest_run(token).is_some()
}

/// What a chord that takes `beats` of a bar of `bar` beats (each a
/// 1/`unit` note) is given: `_2`, `_4.`, or nothing for the whole bar where
/// no one note fills it (a bare chord is a bar long in any meter).
fn share_suffix(beats: f64, bar: f64, unit: u32) -> String {
    let whole = |beats: f64| beats / f64::from(unit.max(1));
    let is = |a: f64, b: f64| (a - b).abs() < 0.001;
    let note = [1_u32, 2, 4, 8, 16, 32].into_iter().find_map(|n| {
        let plain = 1.0 / f64::from(n);
        if is(whole(beats), plain) {
            Some(format!("_{n}"))
        } else if is(whole(beats), plain * 1.5) {
            Some(format!("_{n}."))
        } else {
            None
        }
    });
    if is(beats, bar) && !is(whole(bar), 1.0) {
        return String::new();
    }
    // Chords no one note shares a bar between: as in 4/4, halves, quarters…
    note.unwrap_or_else(|| {
        [2_u32, 4, 8, 16]
            .into_iter()
            .find(|n| is(beats, bar / f64::from(*n)))
            .map_or_else(|| "_1".to_owned(), |n| format!("_{n}"))
    })
}

/// How `chords` chords share a bar of `beats` 1/`unit` beats that no one
/// note divides: by its groups as it's counted, the threes of an eighths
/// meter first (7/8 is 3+4, or 3+2+2), and 5/4 as 3+2. None for any other
/// bar.
fn uneven_shares(chords: usize, beats: f64, unit: u32) -> Option<&'static [u8]> {
    let beats = [5_u8, 7].into_iter().find(|n| (beats - f64::from(*n)).abs() < 0.001)?;
    match (chords, beats, unit) {
        (2, 5, _) => Some(&[3, 2]),
        (3, 5, _) => Some(&[2, 1, 2]),
        (4, 5, _) => Some(&[2, 1, 1, 1]),
        (2, 7, 8) => Some(&[3, 4]),
        (2, 7, _) => Some(&[4, 3]),
        (3, 7, 8) => Some(&[3, 2, 2]),
        (3, 7, _) => Some(&[2, 2, 3]),
        (4, 7, _) => Some(&[2, 2, 2, 1]),
        _ => None,
    }
}

impl<'a> ChartParser<'a> {
    /// Apply automatic durations to chords between measure separators
    /// If chords are between | separators, split the measure evenly
    /// Examples:
    ///   "| G C |" → "| G_2 C_2 |" (2 chords = half notes each)
    ///   "G C | D" → "G_2 C_2 | D_1" (2 chords before | = half notes, 1 after = whole)
    ///   "G C E D | A" → "G_4 C_4 E_4 D_4 | A_1" (4 chords before | = quarter notes, 1 after = whole)
    pub(in crate::text::chart::parser) fn apply_auto_durations_between_separators(
        line: &str,
        beats_per_measure: f64,
        beat_unit: u32,
    ) -> String {
        use chord_chart::chart::commands::Command;

        // Check if line has any separators - if not, return as-is
        if !line.contains('|') {
            return line.to_string();
        }

        // Split by | to get segments
        // (A `|` in quoted words is no separator.)
        let mut quoted = false;
        let segments: Vec<&str> = line
            .split(|c| {
                quoted ^= c == '"';
                c == '|' && !quoted
            })
            .collect();
        // The repeat signs are markers beside a barline by now
        // (`normalize_repeat_barlines`).
        let only_repeats = segments.windows(2).all(|sides| {
            let closes = sides[0]
                .split_whitespace()
                .last()
                .is_some_and(|token| token.starts_with("@repeat-end"));
            closes || sides[1].split_whitespace().next() == Some("@repeat-start")
        });
        let mut result = String::new();

        // The meter in force: one written in the line is its bar's (`!T3/4`),
        // or that bar's and the rest of the line's (`T3/4`).
        let mut prevailing = (beats_per_measure, beat_unit);

        for (i, segment) in segments.iter().enumerate() {
            let segment = segment.trim();
            let mut meter = prevailing;
            for token in segment.split_whitespace() {
                let (once, token) = token.strip_prefix('!').map_or((false, token), |token| (true, token));
                if let Some((beats, unit)) = token.strip_prefix('T').and_then(Self::parse_time_signature) {
                    meter = (f64::from(beats), u32::from(unit));
                    if !once {
                        prevailing = meter;
                    }
                }
            }
            let (beats_per_measure, beat_unit) = meter;

            // Handle empty segments (multiple | in a row or at start/end)
            if segment.is_empty() {
                // Add separator if not at the very end
                if i < segments.len() - 1 {
                    if !result.is_empty() {
                        result.push(' ');
                    }
                    result.push('|');
                }
                continue;
            }

            // Count chords in this segment (exclude commands, cues, dot repeats, etc.)
            // Count ALL chords, even those with explicit durations, to calculate segment duration
            let token_spans = tokenize_with_spans(segment);
            let tokens: Vec<&str> = token_spans.iter().map(|span| &segment[span.as_range()]).collect();

            // Build a mask of which tokens are inside m{...} melody blocks
            // so we can skip them for chord counting and duration assignment
            let mut in_melody = false;
            let melody_mask: Vec<bool> = tokens
                .iter()
                .map(|t| {
                    if t.starts_with("m{") {
                        in_melody = true;
                        return true; // the m{ token itself is part of the melody
                    }
                    if in_melody {
                        if t.contains('}') {
                            in_melody = false;
                        }
                        return true;
                    }
                    false
                })
                .collect();

            // Mask annotation tokens that carry no rhythmic duration:
            // `dyn <level> [placement]` and `hairpin <dir> <span> [placement]`.
            // Like melody blocks, these must not be counted as chords or receive
            // auto-durations, or they steal beats from the real chords and
            // inflate the measure count (e.g. `dyn mp C#m //.` -> two measures).
            let annotation_mask: Vec<bool> = {
                let mut mask = vec![false; tokens.len()];
                let mut i = 0;
                while i < tokens.len() {
                    let consumed = match tokens[i] {
                        "dyn" | "dynamic" => {
                            // keyword + level + optional placement
                            let mut n = 1;
                            if i + n < tokens.len() {
                                n += 1;
                            }
                            if i + n < tokens.len() && Self::parse_placement(tokens[i + n]).is_some() {
                                n += 1;
                            }
                            n
                        }
                        "hairpin" => {
                            // keyword + direction + span + optional placement
                            let mut n = 1;
                            if i + n < tokens.len() {
                                n += 1;
                            }
                            if i + n < tokens.len() {
                                n += 1;
                            }
                            if i + n < tokens.len() && Self::parse_placement(tokens[i + n]).is_some() {
                                n += 1;
                            }
                            n
                        }
                        _ => Pace::read(&tokens[i..]).map_or(0, |(_, read)| read),
                    };
                    if consumed > 0 {
                        for slot in mask.iter_mut().skip(i).take(consumed) {
                            *slot = true;
                        }
                        i += consumed;
                    } else {
                        i += 1;
                    }
                }
                mask
            };

            // Check if segment has standalone slashes (e.g., "/", "//", "///", "////")
            // If so, don't apply auto-duration - the slashes provide duration info
            let has_standalone_slashes = tokens.iter().any(|t| t.chars().all(|c| c == '/') && !t.is_empty());
            let has_chord_length_directive = tokens
                .iter()
                .any(|t| *t == "\\ChordLength" || *t == "\\duration" || *t == "\\Duration");

            let chord_count = tokens
                .iter()
                .enumerate()
                .filter(|(i, t)| {
                    // Skip tokens inside melody blocks or annotation sequences
                    if melody_mask[*i] || annotation_mask[*i] || takes_no_beats(t) {
                        return false;
                    }
                    // Count as chord if it's not a command, cue, or other special token.
                    // Dot repeats ARE counted - they occupy time in the measure.
                    // `$name` melody-variable recall is NOT a chord — it shouldn't
                    // shrink the chord-duration share for the real chords in the bar.
                    !t.starts_with('\\')
                        && !t.starts_with('/')
                        && !t.starts_with('@')
                        && !t.starts_with('"')
                        && !t.starts_with("^\"")
                        && !t.starts_with("_\"")
                        && !t.starts_with('$')
                        && **t != "%"
                        && !t.starts_with("%%")
                        && Command::parse_stop_token(t).is_none()
                })
                .count();

            // Check if segment has melody blocks — don't apply auto-duration to melody measures
            // as it would make the chord look like explicit rhythm notation
            let has_melody_block = melody_mask.iter().any(|&m| m);

            // Count chords WITHOUT explicit durations (these need auto-duration)
            // If segment has standalone slashes or melody blocks, skip auto-duration entirely
            let chords_needing_duration = if has_standalone_slashes || has_melody_block || has_chord_length_directive {
                0 // Don't apply auto-duration when slashes or melodies are present
            } else {
                tokens
                    .iter()
                    .enumerate()
                    .filter(|(i, t)| {
                        // Skip tokens inside melody blocks or annotation sequences
                        if melody_mask[*i] || annotation_mask[*i] || takes_no_beats(t) {
                            return false;
                        }
                        !t.starts_with('\\')
                            && !t.starts_with('/')
                            && !t.starts_with('@')
                            && !t.starts_with('"')
                        && !t.starts_with("^\"")
                        && !t.starts_with("_\"")
                            && !t.starts_with('$')
                            && **t != "%"
                        && !t.starts_with("%%")
                            && !t.contains('_')
                            && **t != "." // Dot repeats handle their own duration
                            && Command::parse_stop_token(t).is_none()
                    })
                    .count()
            };

            // Calculate duration per chord
            // If all chords have explicit durations, use whole note as default
            // Otherwise, split the measure evenly among all chords (including those with explicit durations)
            let duration_per_chord = if chord_count > 0 {
                beats_per_measure / chord_count as f64
            } else {
                beats_per_measure
            };

            // Apply auto-duration if there are chords that need it.
            // For multi-chord segments (including the last one), chords should share
            // the measure evenly. A single chord in the last segment takes a full measure.
            let should_apply_auto_duration = chords_needing_duration > 0;

            // On a line with repeat signs and no barline, a chord alone is the
            // bar it is without them: a length would make it a hold, which is
            // what `!A` asks for.
            let held = tokens.iter().any(|token| token.starts_with('!') && !token.starts_with("!T"));
            let suffix = if chord_count == 1 && only_repeats && !held {
                String::new()
            } else {
                share_suffix(duration_per_chord, beats_per_measure, beat_unit)
            };
            // Each chord's own, where the bar doesn't divide evenly.
            let uneven = if chords_needing_duration == chord_count {
                uneven_shares(chord_count, beats_per_measure, beat_unit)
            } else {
                None
            };
            let mut uneven = uneven
                .unwrap_or_default()
                .iter()
                .map(|beats| share_suffix(f64::from(*beats), beats_per_measure, beat_unit));

            // Rebuild segment with durations
            let mut segment_result = String::new();
            for (tok_idx, token) in tokens.iter().enumerate() {
                if !segment_result.is_empty() {
                    segment_result.push(' ');
                }

                // Keep melody-block and annotation tokens as-is (no duration mangling)
                if melody_mask[tok_idx] || annotation_mask[tok_idx] || takes_no_beats(token) {
                    segment_result.push_str(token);
                    continue;
                }

                // Check if this is a chord (not a command, cue, dot repeat, stop token,
                // or `$name` melody-variable recall — those must round-trip unchanged).
                let is_dot_repeat = *token == ".";
                let is_measure_repeat = *token == "%" || token.starts_with("%%");
                let is_stop_token = Command::parse_stop_token(token).is_some();
                // `^"…"` and `_"…"` are staff text, not chords. Appending a
                // duration to one leaves `^"Back to top"_2`, which no longer
                // ends in a quote and so stops being staff text at all — the
                // cue was silently dropped from any bar that also carried an
                // explicit duration.
                let is_annotation = token.starts_with('"') || token.starts_with("^\"") || token.starts_with("_\"");
                if !token.starts_with('\\')
                    && !token.starts_with('/')
                    && !token.starts_with('@')
                    && !is_annotation
                    && !token.starts_with('$')
                    && !is_dot_repeat
                    && !is_measure_repeat
                    && !is_stop_token
                {
                    // Check if token already has a duration
                    if token.contains('_') {
                        // Already has duration, keep as is
                        segment_result.push_str(token);
                    } else if should_apply_auto_duration {
                        // Add automatic duration
                        segment_result.push_str(token);
                        segment_result.push_str(uneven.next().as_ref().unwrap_or(&suffix));
                    } else {
                        // No chords need duration, keep as is
                        segment_result.push_str(token);
                    }
                } else {
                    // Keep non-chord tokens (commands, cues, dot repeats) as is
                    segment_result.push_str(token);
                }
            }

            if !result.is_empty() && !segment_result.is_empty() {
                result.push(' ');
            }
            result.push_str(&segment_result);

            // Add separator if not last segment
            if i < segments.len() - 1 {
                result.push(' ');
                result.push('|');
            }
        }

        result
    }
}

/// Whether `token` can only be a key written in a bar: `#G`, `bBb`, `#Am`,
/// and minor on a sharp or a flat, `#F#m`; not a chord like `bbmaj7`.
pub(super) fn looks_like_key(token: &str) -> bool {
    let signed = token.starts_with('#') || token.starts_with('b');
    signed && (token.len() <= 3 || matches!(token.as_bytes(), [_, b'A'..=b'G', b'#' | b'b', b'm']))
}
