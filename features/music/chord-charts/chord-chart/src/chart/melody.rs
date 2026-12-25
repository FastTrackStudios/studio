//! Melody notation system
//!
//! Provides a system for notating melodic lines with pitches and rhythms.
//!
//! Syntax:
//! - `m{ C8 D8 E4 }` - inline melody block
//! - `m{ C_8 D_8 E_4 }` - inline melody block (legacy underscore form)
//! - `mainRiff = m{ C8 D8 E4 }` - variable assignment
//! - `$mainRiff` - variable reference
//!
//! Note format: `<pitch><modifiers><duration>` or `<pitch><modifiers>_<duration>`
//! - Pitch: C, D, E, F, G, A, B (with optional # or b) OR scale degrees 1-7
//! - Octave modifiers: `'` to jump up an octave, `,` to drop down an octave
//! - Octave: explicit absolute octave via `:` (e.g. `C:4`), overriding relative
//!   mode. The legacy bare-digit underscore form (`C5_4`) is still accepted.
//! - Duration: Lilypond-style (4 = quarter, 8 = eighth, 16 = sixteenth, etc.)
//! - Triplets: trailing `t` (e.g. `4t`, `8t`)
//!
//! Relative mode (default): Each note chooses the closest octave to the previous note.
//! Use `'` or `,` to force octave jumps when the closest isn't what you want.
//!
//! Examples:
//! - `C4` - C quarter note (relative to previous)
//! - `C_4` - C quarter note (legacy underscore form)
//! - `D#'8` - D# eighth note, one octave up from closest
//! - `Bb,2` - Bb half note, one octave down from closest
//! - `C:48` - C in octave 4, eighth note (explicit octave via `:`)
//! - `C5_4` - C5 quarter note (legacy explicit octave)
//! - `3_8` - Scale degree 3 eighth note
//! - `r4` - quarter rest

use crate::core::TupletRatio;
use crate::time::AbsolutePosition;
use facet::Facet;
use std::collections::HashMap;
use std::fmt;

/// Pitch class values for interval calculation (C=0, D=2, E=4, F=5, G=7, A=9, B=11)
const PITCH_CLASS: [(&str, i8); 7] = [("C", 0), ("D", 2), ("E", 4), ("F", 5), ("G", 7), ("A", 9), ("B", 11)];

/// Scale degree to pitch letter mapping (1=C, 2=D, etc. in C major)
const SCALE_DEGREES: [&str; 7] = ["C", "D", "E", "F", "G", "A", "B"];

/// Octave modifier for relative pitch calculation
#[derive(Debug, Clone, Copy, PartialEq, Eq, Facet, Default)]
#[repr(u8)]
pub enum OctaveModifier {
    /// No modifier - use closest octave (relative mode)
    #[default]
    None,
    /// `'` - force one octave up from closest
    Up,
    /// `,` - force one octave down from closest
    Down,
    /// Multiple `'` marks.
    UpBy(u8),
    /// Multiple `,` marks.
    DownBy(u8),
}

/// A single note in a melody
#[derive(Debug, Clone, PartialEq, Facet)]
pub struct MelodyNote {
    /// The pitch name (C, D, E, F, G, A, B) with optional accidental
    /// "r" for rest, "s" for invisible space
    pub pitch: String,

    /// Explicit octave number (None = use relative mode)
    pub octave: Option<u8>,

    /// Octave modifier for relative mode (`'` or `,`)
    pub octave_modifier: OctaveModifier,

    /// Duration as a Lilypond-style value (4 = quarter, 8 = eighth, etc.)
    pub duration: u8,

    /// Is this note dotted?
    pub dotted: bool,

    /// The tuplet it is in: so many notes of its value in the time of so
    /// many (`C8t`, three eighths in the time of two; `C16t5`, five in the
    /// time of four; `C8t2:3`, both written).
    #[facet(default)]
    pub tuplet: Option<TupletRatio>,

    /// Original scale degree if parsed from number (1-7)
    pub scale_degree: Option<u8>,

    /// Position in the song (set during position calculation)
    pub position: Option<AbsolutePosition>,

    /// Additional pitches that share this note's stem — e.g. octave
    /// doublings or chord-notes from a `<note><chord>` MusicXML
    /// continuation. Each entry is `(pitch_name, octave)`; rendered as
    /// extra noteheads stacked on the same stem.
    #[facet(default)]
    pub extra_pitches: Vec<(String, Option<u8>)>,

    /// Relative octave modifiers for `extra_pitches`. Kept parallel to
    /// `extra_pitches`; missing entries default to `OctaveModifier::None`.
    #[facet(default)]
    pub extra_pitch_modifiers: Vec<OctaveModifier>,

    /// True when this note is tied INTO the next note (`<tie type="start"/>`).
    #[facet(default)]
    pub tie_start: bool,
    /// True when this note is tied FROM the previous note (`<tie type="stop"/>`).
    #[facet(default)]
    pub tie_stop: bool,
    /// A slur begins on this note (`E:48(`).
    #[facet(default)]
    pub slur_start: bool,
    /// A slur ends on this note (`C:54)`).
    #[facet(default)]
    pub slur_stop: bool,
    /// A beam written by hand begins on this note (`C:48[`), in place of
    /// the meter's own; `C:48[]` is one note alone.
    #[facet(default)]
    pub beam_start: bool,
    /// The beam written by hand ends on this note (`F:48]`).
    #[facet(default)]
    pub beam_stop: bool,
    /// Articulations, by name: `staccato` (`-.`), `accent` (`->`),
    /// `tenuto` (`--`), `marcato` (`-^`), `staccatissimo` (`-!`),
    /// `fall` (`-fall`), `fermata` (`-fermata`); and a drum note's:
    /// `cross` (`-x`), `ghost` (`-ghost`), `tremolo1` to `tremolo3`
    /// (`-trem1` to `-trem3`). Small notes before it: `flam` (`-flam`), one on
    /// its own pitch, `drag` (`-drag`), two, and `grace:B3.C4`
    /// (`-grace:B3.C4`), one or two of these pitches ([`grace_pitches`]).
    #[facet(default)]
    pub articulations: Vec<String>,

    /// The lyric syllable sung on this note (karaoke / vocal lanes). `None`
    /// means no syllable here — either an instrumental note or a melisma
    /// continuation (the previous syllable is held across this note).
    #[facet(default)]
    pub lyric: Option<String>,
}

impl MelodyNote {
    /// Create a new melody note
    pub fn new(pitch: impl Into<String>, duration: u8) -> Self {
        Self {
            pitch: pitch.into(),
            octave: None,
            octave_modifier: OctaveModifier::None,
            duration,
            dotted: false,
            tuplet: None,
            scale_degree: None,
            position: None,
            extra_pitches: Vec::new(),
            extra_pitch_modifiers: Vec::new(),
            tie_start: false,
            tie_stop: false,
            slur_start: false,
            slur_stop: false,
            beam_start: false,
            beam_stop: false,
            articulations: Vec::new(),
            lyric: None,
        }
    }

    /// Create a rest
    pub fn rest(duration: u8) -> Self {
        Self {
            pitch: "r".to_string(),
            octave: None,
            octave_modifier: OctaveModifier::None,
            duration,
            dotted: false,
            tuplet: None,
            scale_degree: None,
            position: None,
            extra_pitches: Vec::new(),
            extra_pitch_modifiers: Vec::new(),
            tie_start: false,
            tie_stop: false,
            slur_start: false,
            slur_stop: false,
            beam_start: false,
            beam_stop: false,
            articulations: Vec::new(),
            lyric: None,
        }
    }

    /// Set the octave
    pub fn with_octave(mut self, octave: u8) -> Self {
        self.octave = Some(octave);
        self
    }

    /// Attach a lyric syllable to this note.
    pub fn with_lyric(mut self, lyric: impl Into<String>) -> Self {
        self.lyric = Some(lyric.into());
        self
    }

    /// Make this note dotted
    pub fn dotted(mut self) -> Self {
        self.dotted = true;
        self
    }

    /// Check if this is a rest
    pub fn is_rest(&self) -> bool {
        self.pitch == "r"
    }

    /// Check if this is an invisible space placeholder
    pub fn is_space(&self) -> bool {
        self.pitch == "s"
    }

    /// Set the octave modifier
    pub fn with_octave_modifier(mut self, modifier: OctaveModifier) -> Self {
        self.octave_modifier = modifier;
        self
    }

    /// Get the pitch class (0-11) for this note, ignoring octave
    /// Returns None for rests
    pub fn pitch_class(&self) -> Option<i8> {
        if self.is_rest() || self.is_space() {
            return None;
        }

        let base_pitch = self.pitch.chars().next()?;
        let base_class = PITCH_CLASS.iter().find(|(p, _)| p.starts_with(base_pitch)).map(|(_, c)| *c)?;

        Some((base_class + alteration(&self.pitch)).rem_euclid(12))
    }

    /// The note as it is in `key`: one written as a scale degree (`3`, `7b`)
    /// by its name there, for `pitch` holds it as in C. The line keeps its
    /// shape, all of it moved to the tonic nearest to C. Any other note, and
    /// one whose octave isn't known yet, is as it was.
    #[must_use]
    pub fn sounded_in(&self, key: &crate::key::Key) -> Self {
        let mut note = self.clone();
        let (Some(_), Some(octave)) = (self.scale_degree, self.octave) else {
            return note;
        };
        if let Some((pitch, octave)) = degree_in(key, &self.pitch, octave) {
            (note.pitch, note.octave, note.scale_degree) = (pitch, Some(octave), None);
        }
        for (pitch, octave) in &mut note.extra_pitches {
            if let Some((named, at)) = octave.and_then(|octave| degree_in(key, pitch, octave)) {
                (*pitch, *octave) = (named, Some(at));
            }
        }
        note
    }

    /// Resolve the absolute octave for this note given a reference pitch
    ///
    /// In relative mode (no explicit octave), chooses the closest octave to the reference.
    /// Applies octave modifiers (`'` or `,`) after finding closest.
    ///
    /// # Arguments
    /// * `ref_pitch_class` - Pitch class of the reference note (0-11)
    /// * `ref_octave` - Octave of the reference note
    ///
    /// # Returns
    /// The resolved octave for this note
    pub fn resolve_octave(&self, ref_pitch_class: i8, ref_octave: u8) -> u8 {
        // If explicit octave is set, use it (ignores modifiers)
        if let Some(oct) = self.octave {
            return oct;
        }

        let Some(this_class) = pitch_class_for_name(&self.pitch) else {
            return ref_octave; // Rest, keep same octave context
        };

        let ref_abs = absolute_pitch_value(ref_pitch_class, ref_octave);
        let base_octave = ref_octave.saturating_sub(1).saturating_add(0).saturating_sub(0);
        let candidates = [ref_octave.saturating_sub(1), ref_octave, ref_octave.saturating_add(1)];
        let base_octave = candidates
            .into_iter()
            .min_by_key(|octave| {
                let abs = absolute_pitch_value(this_class, *octave);
                ((abs - ref_abs).abs(), (i16::from(*octave) - i16::from(ref_octave)).abs())
            })
            .unwrap_or(base_octave);

        // Apply octave modifier
        match self.octave_modifier {
            OctaveModifier::None => base_octave,
            OctaveModifier::Up => base_octave.saturating_add(1),
            OctaveModifier::Down => base_octave.saturating_sub(1),
            OctaveModifier::UpBy(count) => base_octave.saturating_add(count),
            OctaveModifier::DownBy(count) => base_octave.saturating_sub(count),
        }
    }

    /// Parse a melody note from a string
    ///
    /// Format: `<pitch><modifiers><duration>` or `<pitch><modifiers>_<duration>`
    ///
    /// Pitch can be:
    /// - Letter: C, D, E, F, G, A, B (case-insensitive)
    /// - With accidental: C#, Db, F#, Bb, etc.
    /// - Scale degree: 1, 2, 3, 4, 5, 6, 7
    ///
    /// Modifiers (after pitch, before underscore):
    /// - `'` - octave up
    /// - `,` - octave down
    /// - Number - explicit octave (e.g., C5, D#4)
    ///
    /// Examples:
    /// - `C_4` - C quarter note (relative mode)
    /// - `D#'_8` - D# eighth note, one octave up
    /// - `Bb,_2.` - Bb dotted half note, one octave down
    /// - `C5_4` - C5 quarter note (explicit octave)
    /// - `3_8` - Scale degree 3 eighth note
    /// - `r_4` - quarter rest
    pub fn parse(s: &str) -> Result<Self, String> {
        let mut s = s.trim();

        if s.is_empty() {
            return Err("Empty note string".to_string());
        }

        // Leading marks: `~` ties from the note before, `(` starts a slur,
        // `[` a beam. `(C:4 D:4)` is how a slur is written by hand;
        // `C:4( D:4)` is how it prints.
        let (mut tie_stop, mut slur_start, mut beam_start) = (false, false, false);
        loop {
            if let Some(rest) = s.strip_prefix('~') {
                tie_stop = true;
                s = rest.trim_start();
            } else if let Some(rest) = s.strip_prefix('(') {
                slur_start = true;
                s = rest.trim_start();
            } else if let Some(rest) = s.strip_prefix('[') {
                beam_start = true;
                s = rest.trim_start();
            } else {
                break;
            }
        }
        // Trailing marks, in any order: `~` ties into the next note, `(`
        // starts a slur, `)` ends one; `[` and `]` a beam.
        let (mut tie_start, mut slur_stop, mut beam_stop) = (false, false, false);
        let mut articulations: Vec<String> = Vec::new();
        loop {
            if let Some((rest, name)) = strip_articulation(s) {
                articulations.insert(0, name.to_string());
                s = rest.trim_end();
            } else if let Some(rest) = s.strip_suffix('~') {
                tie_start = true;
                s = rest.trim_end();
            } else if let Some(rest) = s.strip_suffix('(') {
                slur_start = true;
                s = rest.trim_end();
            } else if let Some(rest) = s.strip_suffix(')') {
                slur_stop = true;
                s = rest.trim_end();
            } else if let Some(rest) = s.strip_suffix('[') {
                beam_start = true;
                s = rest.trim_end();
            } else if let Some(rest) = s.strip_suffix(']') {
                beam_stop = true;
                s = rest.trim_end();
            } else {
                break;
            }
        }

        let (pitch_part, duration, dotted, tuplet, _underscore_form) = Self::split_pitch_and_duration(s)?;

        // `/8`, `/4.`: a rhythm slash inside a melody line, so a bar can play
        // its chord as slashes (hits) and then switch to written notes. It
        // has no pitch; the engraver draws a slash head on the middle line.
        if pitch_part == "/" {
            let mut note = Self::new("/", duration);
            note.dotted = dotted;
            note.tuplet = tuplet;
            note.tie_start = tie_start;
            note.tie_stop = tie_stop;
            note.articulations = articulations;
            (note.beam_start, note.beam_stop) = (beam_start, beam_stop);
            return Ok(note);
        }

        if let Some((group_modifier, inner)) = split_chord_note_group_pitch_part(pitch_part) {
            let mut pitches = split_melody_tokens(inner);
            let first = pitches.next().ok_or_else(|| format!("Empty chord-note group: {}", s))?;
            let mut primary = Self::parse(&format!("{first}{duration}"))?;
            primary.octave_modifier = combine_octave_modifiers(primary.octave_modifier, group_modifier);
            primary.dotted = dotted;
            primary.tuplet = tuplet;
            for pitch in pitches {
                let mut extra = Self::parse(&format!("{pitch}{duration}"))?;
                extra.octave_modifier = combine_octave_modifiers(extra.octave_modifier, group_modifier);
                primary.extra_pitches.push((extra.pitch, extra.octave));
                primary.extra_pitch_modifiers.push(extra.octave_modifier);
            }
            primary.tie_start = tie_start;
            primary.tie_stop = tie_stop;
            primary.slur_start = slur_start;
            primary.slur_stop = slur_stop;
            (primary.beam_start, primary.beam_stop) = (beam_start, beam_stop);
            primary.articulations = articulations;
            return Ok(primary);
        }

        // Check for rest or invisible space
        if matches!(pitch_part, "r" | "R" | "s" | "S") {
            return Ok(MelodyNote {
                pitch: pitch_part.to_ascii_lowercase(),
                octave: None,
                octave_modifier: OctaveModifier::None,
                duration,
                dotted,
                tuplet,
                scale_degree: None,
                position: None,
                extra_pitches: Vec::new(),
                extra_pitch_modifiers: Vec::new(),
                tie_start,
                tie_stop,
                slur_start,
                slur_stop,
                beam_start,
                beam_stop,
                articulations: articulations.clone(),
                lyric: None,
            });
        }

        let mut chars = pitch_part.chars().peekable();
        let leading_octave_modifier = Self::parse_octave_modifier(&mut chars);
        let first_char = *chars.peek().ok_or("Missing pitch")?;

        // Check if it's a scale degree (starts with 1-7)
        if first_char.is_ascii_digit() {
            let degree: u8 = chars.next().unwrap().to_digit(10).ok_or("Invalid scale degree")? as u8;

            if !(1..=7).contains(&degree) {
                return Err(format!("Scale degree must be 1-7, got {}", degree));
            }

            // Convert to pitch letter
            let pitch = SCALE_DEGREES[(degree - 1) as usize].to_string();

            // Check for accidental after the number
            let mut final_pitch = pitch;
            take_accidental(&mut chars, &mut final_pitch);

            // Check for octave modifier
            let parsed_modifier = Self::parse_octave_modifier(&mut chars);
            let octave_modifier = if matches!(leading_octave_modifier, OctaveModifier::None) {
                parsed_modifier
            } else {
                leading_octave_modifier
            };

            // Check for explicit octave
            let octave = Self::parse_explicit_octave(&mut chars)?;

            return Ok(MelodyNote {
                pitch: final_pitch,
                octave,
                octave_modifier,
                duration,
                dotted,
                tuplet,
                scale_degree: Some(degree),
                position: None,
                extra_pitches: Vec::new(),
                extra_pitch_modifiers: Vec::new(),
                tie_start,
                tie_stop,
                slur_start,
                slur_stop,
                beam_start,
                beam_stop,
                articulations: articulations.clone(),
                lyric: None,
            });
        }

        // Parse pitch letter
        let pitch_letter = chars.next().ok_or("Missing pitch letter")?.to_uppercase().to_string();

        if !matches!(pitch_letter.as_str(), "C" | "D" | "E" | "F" | "G" | "A" | "B") {
            return Err(format!("Invalid pitch letter: {}", pitch_letter));
        }

        // Its accidental (# = sharp, b = flat, n = natural, ## and bb double)
        let mut pitch = pitch_letter;
        take_accidental(&mut chars, &mut pitch);

        // Check for octave modifier
        let parsed_modifier = Self::parse_octave_modifier(&mut chars);
        let octave_modifier = if matches!(leading_octave_modifier, OctaveModifier::None) {
            parsed_modifier
        } else {
            leading_octave_modifier
        };

        // Check for explicit octave
        let octave = Self::parse_explicit_octave(&mut chars)?;

        Ok(MelodyNote {
            pitch,
            octave,
            octave_modifier,
            duration,
            dotted,
            tuplet,
            scale_degree: None,
            position: None,
            extra_pitches: Vec::new(),
            extra_pitch_modifiers: Vec::new(),
            tie_start,
            tie_stop,
            slur_start,
            slur_stop,
            beam_start,
            beam_stop,
            articulations: articulations.clone(),
            lyric: None,
        })
    }

    fn split_pitch_and_duration(s: &str) -> Result<(&str, u8, bool, Option<TupletRatio>, bool), String> {
        if let Some((pitch_part, duration_part)) = s.split_once('_') {
            let (duration, dotted, tuplet) = Self::parse_duration_part(duration_part)?;
            return Ok((pitch_part, duration, dotted, tuplet, true));
        }

        // A `:`-introduced octave takes a single digit (`C:4`); a duration, when
        // present, follows it with no separator (`C:48` = octave 4, eighth). The
        // octave digit therefore belongs to the pitch, not the duration.
        if let Some(colon) = melody_octave_colon(without_tuplet(s)) {
            let oct_digit = colon + 1;
            if s[oct_digit..].chars().next().is_some_and(|c| c.is_ascii_digit()) {
                let dur_start = oct_digit + 1;
                let (pitch_part, duration_part) = s.split_at(dur_start);
                if duration_part.is_empty() {
                    return Err(format!("Melody note '{}' has an octave but no duration", s));
                }
                let (duration, dotted, tuplet) = Self::parse_duration_part(duration_part)?;
                return Ok((pitch_part, duration, dotted, tuplet, false));
            }
        }

        let duration_start = without_tuplet(s)
            .char_indices()
            .rfind(|(_, c)| !c.is_ascii_digit() && *c != '.' && *c != 't')
            .map(|(idx, c)| idx + c.len_utf8())
            .unwrap_or(0);

        if duration_start >= s.len() {
            return Err(format!(
                "Invalid note format '{}': expected <pitch><duration> or <pitch>_<duration>",
                s
            ));
        }

        let (pitch_part, duration_part) = s.split_at(duration_start);
        if pitch_part.is_empty() || duration_part.is_empty() {
            return Err(format!(
                "Invalid note format '{}': expected <pitch><duration> or <pitch>_<duration>",
                s
            ));
        }

        let (duration, dotted, tuplet) = Self::parse_duration_part(duration_part)?;
        Ok((pitch_part, duration, dotted, tuplet, false))
    }

    fn parse_duration_part(duration_part: &str) -> Result<(u8, bool, Option<TupletRatio>), String> {
        let mut digits = String::new();
        let mut dotted = false;
        let mut triplet = false;
        let plain = without_tuplet(duration_part);
        let mut tuplet = duration_part
            .strip_prefix(plain)
            .filter(|suffix| !suffix.is_empty())
            .map(tuplet_suffix)
            .transpose()?;

        for c in plain.chars() {
            match c {
                // `C48t5` is no length: digits after the `t` belong to nothing.
                '0'..='9' if !triplet => digits.push(c),
                '.' if !dotted => dotted = true,
                't' if tuplet.is_none() => {
                    triplet = true;
                    tuplet = Some(TupletRatio::TRIPLET);
                }
                _ => return Err(format!("Invalid duration: {}", duration_part)),
            }
        }

        if digits.is_empty() {
            return Err(format!("Invalid duration: {}", duration_part));
        }

        let duration = digits.parse().map_err(|_| format!("Invalid duration: {}", duration_part))?;
        Ok((duration, dotted, tuplet))
    }

    /// Parse octave modifier (`'` or `,`) from character iterator
    fn parse_octave_modifier(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> OctaveModifier {
        let mut up = 0u8;
        let mut down = 0u8;
        while let Some(next) = chars.peek() {
            match next {
                '\'' => {
                    up = up.saturating_add(1);
                    chars.next();
                }
                ',' => {
                    down = down.saturating_add(1);
                    chars.next();
                }
                _ => break,
            }
        }

        match (up, down) {
            (0, 0) => OctaveModifier::None,
            (1, 0) => OctaveModifier::Up,
            (0, 1) => OctaveModifier::Down,
            (count, 0) => OctaveModifier::UpBy(count),
            (0, count) => OctaveModifier::DownBy(count),
            _ => OctaveModifier::None,
        }
    }

    /// Parse an explicit octave from the characters left after the pitch.
    ///
    /// The octave is introduced by `:` — `C:4` is C in octave 4 (the divider
    /// mirrors the `root:quality` colon used in chords). A bare digit with no
    /// colon is still accepted for the underscore form (`C5_4`) so older charts
    /// keep working. The old parenthesised form `C(4)` is no longer an octave.
    fn parse_explicit_octave(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Result<Option<u8>, String> {
        let colon = chars.peek() == Some(&':');
        if colon {
            chars.next();
        }
        let octave = if colon || chars.peek().is_some_and(|c| c.is_ascii_digit()) {
            let mut digits = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_ascii_digit() {
                    digits.push(c);
                    chars.next();
                } else {
                    break;
                }
            }
            if digits.is_empty() {
                return Err("Expected an octave number after ':'".to_string());
            }
            Some(digits.parse::<u8>().map_err(|_| format!("Invalid octave: {}", digits))?)
        } else {
            None
        };

        // Anything still unconsumed is malformed — most often a stray `(` from
        // the retired parenthesised octave syntax. Point the writer at `:`.
        if let Some(&c) = chars.peek() {
            return Err(format!("Unexpected '{}' in melody note — write octaves with ':' (e.g. C:4)", c));
        }
        Ok(octave)
    }

    /// Get duration in beats (assuming quarter note = 1 beat)
    pub fn duration_beats(&self) -> f64 {
        let mut base = 4.0 / self.duration as f64;
        if let Some(tuplet) = self.tuplet {
            base *= tuplet.as_f64();
        }
        if self.dotted { base * 1.5 } else { base }
    }
}

impl fmt::Display for MelodyNote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.extra_pitches.is_empty() {
            return write_chord_note(self, f);
        }
        if self.tie_stop {
            write!(f, "~")?;
        }
        // Use scale degree if available, otherwise pitch letter
        if let Some(degree) = self.scale_degree {
            write!(f, "{}", degree)?;
            // Add accidental if present (after removing base letter)
            if self.pitch.len() > 1 {
                write!(f, "{}", &self.pitch[1..])?;
            }
        } else {
            write!(f, "{}", self.pitch)?;
        }

        // Add octave modifier
        match self.octave_modifier {
            OctaveModifier::Up => write!(f, "'")?,
            OctaveModifier::Down => write!(f, ",")?,
            OctaveModifier::UpBy(count) => write!(f, "{}", "'".repeat(count as usize))?,
            OctaveModifier::DownBy(count) => write!(f, "{}", ",".repeat(count as usize))?,
            OctaveModifier::None => {}
        }

        // Add explicit octave if set
        if let Some(oct) = self.octave {
            write!(f, ":{}", oct)?;
        }

        let prefer_bare_duration = self.scale_degree.is_none();
        if prefer_bare_duration {
            write!(f, "{}", self.duration)?;
        } else {
            write!(f, "_{}", self.duration)?;
        }
        if self.dotted {
            write!(f, ".")?;
        }
        if let Some(tuplet) = self.tuplet {
            write!(f, "{}", TupletText(tuplet))?;
        }
        if self.tie_start {
            write!(f, "~")?;
        }
        write_articulations(&self.articulations, f)?;
        if self.slur_stop {
            write!(f, ")")?;
        }
        if self.slur_start {
            write!(f, "(")?;
        }
        write_beam(self, f)
    }
}

fn write_pitch_without_duration(note: &MelodyNote, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    if let Some(degree) = note.scale_degree {
        write!(f, "{}", degree)?;
        if note.pitch.len() > 1 {
            write!(f, "{}", &note.pitch[1..])?;
        }
    } else {
        write!(f, "{}", note.pitch)?;
    }
    match note.octave_modifier {
        OctaveModifier::Up => write!(f, "'")?,
        OctaveModifier::Down => write!(f, ",")?,
        OctaveModifier::UpBy(count) => write!(f, "{}", "'".repeat(count as usize))?,
        OctaveModifier::DownBy(count) => write!(f, "{}", ",".repeat(count as usize))?,
        OctaveModifier::None => {}
    }
    if let Some(oct) = note.octave {
        write!(f, ":{}", oct)?;
    }
    Ok(())
}

fn write_chord_note(note: &MelodyNote, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    if note.tie_stop {
        write!(f, "~")?;
    }
    write!(f, "<")?;
    write_pitch_without_duration(note, f)?;
    for (idx, (pitch, octave)) in note.extra_pitches.iter().enumerate() {
        write!(f, " ")?;
        match note.extra_pitch_modifiers.get(idx).copied().unwrap_or_default() {
            OctaveModifier::Up => write!(f, "'")?,
            OctaveModifier::Down => write!(f, ",")?,
            OctaveModifier::UpBy(count) => write!(f, "{}", "'".repeat(count as usize))?,
            OctaveModifier::DownBy(count) => write!(f, "{}", ",".repeat(count as usize))?,
            OctaveModifier::None => {}
        }
        write!(f, "{pitch}")?;
        if let Some(oct) = octave {
            write!(f, ":{oct}")?;
        }
    }
    write!(f, ">")?;
    let prefer_bare_duration = note.scale_degree.is_none();
    if prefer_bare_duration {
        write!(f, "{}", note.duration)?;
    } else {
        write!(f, "_{}", note.duration)?;
    }
    if note.dotted {
        write!(f, ".")?;
    }
    if let Some(tuplet) = note.tuplet {
        write!(f, "{}", TupletText(tuplet))?;
    }
    if note.tie_start {
        write!(f, "~")?;
    }
    write_articulations(&note.articulations, f)?;
    if note.slur_stop {
        write!(f, ")")?;
    }
    if note.slur_start {
        write!(f, "(")?;
    }
    write_beam(note, f)
}

/// The beams written by hand over a bar's notes, the first and last of each:
/// `ends` says which begin one and which end it. An end with no other end
/// (its note taken away) is none.
#[must_use]
pub fn beams(ends: impl IntoIterator<Item = (bool, bool)>) -> Vec<(usize, usize)> {
    let mut open = None;
    let mut out = Vec::new();
    for (at, (begins, stops)) in ends.into_iter().enumerate() {
        open = if begins { Some(at) } else { open };
        if stops && let Some(first) = open.take() {
            out.push((first, at));
        }
    }
    out
}

/// Whether the stem of a note, or of the notes under one beam, goes up by
/// itself: `lines` is how far above the staff's middle line they are, summed.
#[must_use]
pub const fn stem_up(lines: i32) -> bool {
    lines <= 0
}

/// The ends of a beam written by hand that `note` has.
fn write_beam(note: &MelodyNote, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(if note.beam_start { "[" } else { "" })?;
    f.write_str(if note.beam_stop { "]" } else { "" })
}

/// The articulation marks a note may carry after it, LilyPond's spellings.
const ARTICULATION_MARKS: [(&str, &str); 17] = [
    ("-fermata", "fermata"),
    ("-fall", "fall"),
    ("-.", "staccato"),
    ("->", "accent"),
    ("--", "tenuto"),
    ("-^", "marcato"),
    ("-!", "staccatissimo"),
    ("-x", "cross"),
    ("-ghost", "ghost"),
    ("-trem1", "tremolo1"),
    ("-trem2", "tremolo2"),
    ("-trem3", "tremolo3"),
    ("-flam", "flam"),
    ("-drag", "drag"),
    ("-lv", "let-ring"),
    ("-up", "stem-up"),
    ("-down", "stem-down"),
];

/// The pitches of a grace note's mark, first to last: `grace:B3.C#4` is a B
/// in octave 3, then a C sharp in 4. None for any other mark, for more than
/// two, or for a pitch with no octave.
#[must_use]
pub fn grace_pitches(mark: &str) -> Option<Vec<(String, u8)>> {
    let pitch = |text: &str| {
        let name = text.strip_suffix(|c: char| c.is_ascii_digit())?;
        let octave = text[name.len()..].parse::<u8>().ok()?;
        let accidental = name.strip_prefix(|c: char| c.is_ascii_uppercase() && c <= 'G')?;
        matches!(accidental, "" | "#" | "##" | "b" | "bb" | "n").then(|| (name.to_string(), octave))
    };
    let pitches: Vec<_> = mark.strip_prefix("grace:")?.split('.').map(pitch).collect::<Option<_>>()?;
    (pitches.len() <= 2).then_some(pitches)
}

/// A trailing articulation mark: the note without it, and its name.
fn strip_articulation(s: &str) -> Option<(&str, &str)> {
    let grace = || {
        let at = s.rfind("-grace:")?;
        let name = &s[at + 1..];
        grace_pitches(name).map(|_| (&s[..at], name))
    };
    ARTICULATION_MARKS
        .iter()
        .find_map(|(mark, name)| s.strip_suffix(mark).map(|rest| (rest, *name)))
        .or_else(grace)
}

fn write_articulations(names: &[String], f: &mut fmt::Formatter<'_>) -> fmt::Result {
    for name in names {
        if let Some((mark, _)) = ARTICULATION_MARKS.iter().find(|(_, n)| n == name) {
            write!(f, "{mark}")?;
        } else if grace_pitches(name).is_some() {
            write!(f, "-{name}")?;
        }
    }
    Ok(())
}

/// A token without its trailing marks — ties, slurs, beams, articulations — which
/// are not part of its duration.
fn strip_note_marks(token: &str) -> &str {
    let mut s = token;
    loop {
        if let Some((rest, _)) = strip_articulation(s) {
            s = rest;
        } else if let Some(rest) = s.strip_suffix(&['~', '(', ')', '[', ']'][..]) {
            s = rest;
        } else {
            return s;
        }
    }
}

fn split_melody_tokens(content: &str) -> MelodyTokenIter<'_> {
    MelodyTokenIter { content, cursor: 0 }
}

fn split_chord_note_group_pitch_part(pitch_part: &str) -> Option<(OctaveModifier, &str)> {
    let group_start = pitch_part.find('<')?;
    let group_end = pitch_part.rfind('>')?;
    if group_end + 1 != pitch_part.len() || group_start > group_end {
        return None;
    }
    let modifier_prefix = &pitch_part[..group_start];
    if !modifier_prefix.chars().all(|ch| ch == '\'' || ch == ',') {
        return None;
    }
    let mut chars = modifier_prefix.chars().peekable();
    let modifier = MelodyNote::parse_octave_modifier(&mut chars);
    Some((modifier, &pitch_part[group_start + 1..group_end]))
}

fn combine_octave_modifiers(note: OctaveModifier, group: OctaveModifier) -> OctaveModifier {
    modifier_from_delta(octave_modifier_delta(note) + octave_modifier_delta(group))
}

fn octave_modifier_delta(modifier: OctaveModifier) -> i16 {
    match modifier {
        OctaveModifier::None => 0,
        OctaveModifier::Up => 1,
        OctaveModifier::Down => -1,
        OctaveModifier::UpBy(count) => i16::from(count),
        OctaveModifier::DownBy(count) => -i16::from(count),
    }
}

fn apply_octave_modifier(octave: u8, modifier: OctaveModifier) -> u8 {
    match modifier {
        OctaveModifier::None => octave,
        OctaveModifier::Up => octave.saturating_add(1),
        OctaveModifier::Down => octave.saturating_sub(1),
        OctaveModifier::UpBy(count) => octave.saturating_add(count),
        OctaveModifier::DownBy(count) => octave.saturating_sub(count),
    }
}

fn modifier_from_delta(delta: i16) -> OctaveModifier {
    match delta {
        0 => OctaveModifier::None,
        1 => OctaveModifier::Up,
        -1 => OctaveModifier::Down,
        n if n > 1 => OctaveModifier::UpBy(n as u8),
        n => OctaveModifier::DownBy((-n) as u8),
    }
}

/// Byte index of the `:` that introduces an octave on a melody token, i.e. a
/// `:` that sits outside any `<…>` chord-note group. Returns `None` when there
/// is no such colon (group-internal colons belong to the inner notes).
/// `token` without the tuplet written with its number at its end (`t5`,
/// `t2:3`); a bare `t` stays.
fn without_tuplet(token: &str) -> &str {
    let numbers = token.trim_end_matches(|c: char| c.is_ascii_digit() || c == ':');
    match numbers.strip_suffix('t') {
        Some(plain) if numbers.len() < token.len() && plain.ends_with(|c: char| c.is_ascii_digit() || c == '.') => plain,
        _ => token,
    }
}

/// The ratio `t5` or `t2:3` names: its own, or the usual one of so many notes.
fn tuplet_suffix(suffix: &str) -> Result<TupletRatio, String> {
    let wrong = || format!("`{suffix}` is not a tuplet: write `t`, `t5` or `t5:4`");
    let numbers = suffix.strip_prefix('t').ok_or_else(wrong)?;
    let (notes, of) = match numbers.split_once(':') {
        Some((notes, of)) => (notes, Some(of.parse::<u8>().map_err(|_| wrong())?)),
        None => (numbers, None),
    };
    let notes = notes.parse::<u8>().map_err(|_| wrong())?;
    let ratio = match of {
        Some(of) => TupletRatio::new(notes, of),
        None => TupletRatio::usual(notes).ok_or_else(wrong)?,
    };
    if !(2..=15).contains(&ratio.numerator) || !(1..=16).contains(&ratio.denominator) || ratio.numerator == ratio.denominator {
        return Err(wrong());
    }
    Ok(ratio)
}

/// A tuplet as it's written after a length: as short as it reads back.
pub struct TupletText(pub TupletRatio);

impl fmt::Display for TupletText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ratio = self.0;
        if ratio.is_triplet() {
            write!(f, "t")
        } else if TupletRatio::usual(ratio.numerator) == Some(ratio) {
            write!(f, "t{}", ratio.numerator)
        } else {
            write!(f, "t{ratio}")
        }
    }
}

/// The tuplets of a line of notes, each the notes it holds (from, to) and
/// its ratio. `line` has each note's ratio and its written length, before
/// the ratio, in any one unit. Notes of one ratio are a tuplet once they
/// add up to its count of the shortest of them, or twice or four times
/// that; a run that never does is none.
#[must_use]
pub fn tuplets(line: &[(Option<TupletRatio>, u32)]) -> Vec<(usize, usize, TupletRatio)> {
    let mut out = Vec::new();
    let mut open: Option<(usize, u32, u32, TupletRatio)> = None;
    for (i, &(ratio, written)) in line.iter().enumerate() {
        let Some(ratio) = ratio else {
            open = None;
            continue;
        };
        let (start, sum, shortest) = match open {
            Some((start, sum, shortest, same)) if same == ratio => (start, sum + written, shortest.min(written)),
            _ => (i, written, written),
        };
        // Three triplet eighths, or a triplet quarter and a triplet eighth;
        // or twice that (two sixteenths, two eighths).
        let count = u32::from(ratio.numerator) * shortest;
        let full = count > 0 && sum.is_multiple_of(count) && (sum / count).is_power_of_two();
        open = if full {
            out.push((start, i + 1, ratio));
            None
        } else {
            Some((start, sum, shortest, ratio))
        };
    }
    out
}

fn melody_octave_colon(token: &str) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in token.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            ':' if depth == 0 => return Some(i),
            _ => {}
        }
    }
    None
}

fn melody_token_has_duration(token: &str) -> bool {
    melody_token_duration_start(token).is_some()
}

fn melody_token_duration_suffix(token: &str) -> Result<String, String> {
    let clean_token = token.trim().trim_start_matches(['~', '(', '[']);
    let clean_token = strip_note_marks(clean_token).trim_start_matches('!');
    let Some(start) = melody_token_duration_start(clean_token) else {
        return Err(format!("Melody token '{}' has no duration", token));
    };
    Ok(clean_token[start..].to_string())
}

fn melody_token_duration_start(token: &str) -> Option<usize> {
    // Trailing marks (`~` tie, `(` `)` slur) are not part of the duration.
    let token = strip_note_marks(token.trim().trim_start_matches(['~', '(', '['])).trim_start_matches('!');
    let plain = without_tuplet(token);
    if token.is_empty() {
        return None;
    }
    // An explicit `_` always delimits the duration — check it first, so it wins
    // over a `:` octave (`C:4_8`) or a `>` group close (`<C E>_8`).
    if let Some((idx, suffix)) = token
        .char_indices()
        .find(|(_, c)| *c == '_')
        .map(|(idx, _)| (idx, &token[idx + 1..]))
    {
        return is_melody_duration_suffix(suffix).then_some(idx);
    }
    // A `:` octave takes a single digit; any duration follows it directly. The
    // octave digit itself is never a duration.
    if let Some(colon) = melody_octave_colon(plain) {
        let oct_digit = colon + 1;
        if token[oct_digit..].chars().next().is_some_and(|c| c.is_ascii_digit()) {
            let dur_start = oct_digit + 1;
            let suffix = &token[dur_start..];
            return is_melody_duration_suffix(suffix).then_some(dur_start);
        }
    }
    if let Some(close) = token.rfind('>') {
        let suffix = &token[close + 1..];
        if is_melody_duration_suffix(suffix) {
            return Some(token.len() - suffix.len());
        }
        return None;
    }
    let start = plain
        .char_indices()
        .rfind(|(_, c)| !c.is_ascii_digit() && *c != '.' && *c != 't')
        .map(|(idx, c)| idx + c.len_utf8())?;
    (start < token.len() && is_melody_duration_suffix(&token[start..])).then_some(start)
}

fn is_melody_duration_suffix(suffix: &str) -> bool {
    let suffix = strip_note_marks(suffix);
    if suffix.is_empty() {
        return false;
    }
    MelodyNote::parse_duration_part(suffix).is_ok()
}

struct MelodyTokenIter<'a> {
    content: &'a str,
    cursor: usize,
}

impl<'a> Iterator for MelodyTokenIter<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<Self::Item> {
        let bytes = self.content.as_bytes();
        while self.cursor < bytes.len() && bytes[self.cursor].is_ascii_whitespace() {
            self.cursor += 1;
        }
        if self.cursor >= bytes.len() {
            return None;
        }
        let start = self.cursor;
        while self.cursor < bytes.len() && matches!(bytes[self.cursor], b'~' | b'(' | b'[') {
            self.cursor += 1;
        }
        while self.cursor < bytes.len() && matches!(bytes[self.cursor], b'\'' | b',') {
            self.cursor += 1;
        }
        if self.cursor < bytes.len() && bytes[self.cursor] == b'<' {
            while self.cursor < bytes.len() && bytes[self.cursor] != b'>' {
                self.cursor += 1;
            }
            if self.cursor < bytes.len() {
                self.cursor += 1;
            }
            // The rest of the token is the group's: its duration and any
            // marks after it (`~`, `(`, `)`, `-.`).
            while self.cursor < bytes.len() && !bytes[self.cursor].is_ascii_whitespace() {
                self.cursor += 1;
            }
        } else {
            while self.cursor < bytes.len() && !bytes[self.cursor].is_ascii_whitespace() {
                self.cursor += 1;
            }
        }
        Some(&self.content[start..self.cursor])
    }
}

/// `lane`'s melodies added to a bar that has `melodies`, as a voice of
/// their own when the bar has one already: the next voice up, up to the
/// fourth. A lane is one voice, however many melodies it holds.
pub fn add_voice(melodies: &mut Vec<Melody>, lane: Vec<Melody>) {
    let voice = melodies.iter().map(|m| m.voice + 1).max().unwrap_or(0).min(3);
    melodies.extend(lane.into_iter().map(|mut m| {
        m.voice = (m.voice + voice).min(3);
        m
    }));
}

/// A melody is a sequence of notes
#[derive(Debug, Clone, PartialEq, Facet)]
pub struct Melody {
    /// The notes in this melody
    pub notes: Vec<MelodyNote>,

    /// Optional name (for variable assignment)
    pub name: Option<String>,

    /// Which voice of its bar it is, 0 (the first) to 3: the lanes of a
    /// `<< chords m{ … } ; m{ … } >>` block sound together, each its own
    /// voice, while melodies written one after another in a bar (`C m{ … }
    /// G m{ … }`) are one voice that runs on.
    #[facet(default)]
    pub voice: u8,

    /// Cue notes: another player's line, drawn small over this one's bar so
    /// they know where they are (`m{ cue E:48 … }`).
    #[facet(default)]
    pub cue: bool,
}

impl Melody {
    /// Create a new empty melody
    pub fn new() -> Self {
        Self {
            notes: Vec::new(),
            name: None,
            voice: 0,
            cue: false,
        }
    }

    /// Create a melody with the given notes
    pub fn with_notes(notes: Vec<MelodyNote>) -> Self {
        Self {
            notes,
            name: None,
            voice: 0,
            cue: false,
        }
    }

    /// Set the name (for variable assignment)
    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Add a note to the melody
    pub fn add_note(&mut self, note: MelodyNote) {
        self.notes.push(note);
    }

    /// Get total duration in beats
    pub fn total_beats(&self) -> f64 {
        self.notes.iter().map(|n| n.duration_beats()).sum()
    }

    /// Resolve all relative notes to concrete octaves.
    pub fn resolve_absolute_octaves(&mut self) {
        self.resolve_absolute_octaves_from(0, 4);
    }

    /// Resolve all relative notes to concrete octaves from a starting reference.
    pub fn resolve_absolute_octaves_from(&mut self, mut ref_pitch_class: i8, mut ref_octave: u8) {
        for note in &mut self.notes {
            if note.is_rest() || note.is_space() {
                continue;
            }

            let primary_octave = note.resolve_octave(ref_pitch_class, ref_octave);
            note.octave = Some(primary_octave);
            note.octave_modifier = OctaveModifier::None;

            let note_pitch_class = pitch_class_for_name(&note.pitch);
            let primary_abs = note_pitch_class.map(|pc| absolute_pitch_value(pc, primary_octave));
            let mut lowest_abs = primary_abs;

            let mut group_ref_pitch_class = note_pitch_class.unwrap_or(ref_pitch_class);
            let mut group_ref_octave = primary_octave;

            for idx in 0..note.extra_pitches.len() {
                let (pitch, octave) = &mut note.extra_pitches[idx];
                let modifier = note.extra_pitch_modifiers.get(idx).copied().unwrap_or_default();
                let Some(pc) = pitch_class_for_name(pitch) else {
                    continue;
                };
                let prev_abs = absolute_pitch_value(group_ref_pitch_class, group_ref_octave);
                let resolved = if let Some(octave) = *octave {
                    octave
                } else {
                    let mut octave = group_ref_octave.saturating_sub(1);
                    while absolute_pitch_value(pc, octave) <= prev_abs {
                        octave = octave.saturating_add(1);
                    }
                    apply_octave_modifier(octave, modifier)
                };
                *octave = Some(resolved);
                let abs = absolute_pitch_value(pc, resolved);
                lowest_abs = Some(lowest_abs.map_or(abs, |current| current.min(abs)));
                group_ref_pitch_class = pc;
                group_ref_octave = resolved;
                if let Some(modifier) = note.extra_pitch_modifiers.get_mut(idx) {
                    *modifier = OctaveModifier::None;
                }
            }

            if let Some(abs) = lowest_abs {
                ref_pitch_class = (abs % 12) as i8;
                ref_octave = (abs / 12) as u8;
            }
        }
    }

    /// Parse a melody from a string (the content inside m{ })
    ///
    /// Example: "C_8 D_8 E_4 F_4"
    pub fn parse(content: &str) -> Result<Self, String> {
        Self::parse_with_defaults(content, None, None)
    }

    /// Parse a melody using an optional sticky duration before the first note.
    pub fn parse_with_default_duration(content: &str, default_duration: Option<&str>) -> Result<Self, String> {
        Self::parse_with_defaults(content, default_duration, None)
    }

    /// Parse a melody with optional inherited duration and starting octave.
    pub fn parse_with_defaults(content: &str, default_duration: Option<&str>, default_octave: Option<u8>) -> Result<Self, String> {
        // `cue` first: cue notes.
        let after_cue = content
            .trim_start()
            .strip_prefix("cue")
            .filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace));
        let (cue, content) = (after_cue.is_some(), after_cue.unwrap_or(content));
        let mut notes: Vec<MelodyNote> = Vec::new();
        let mut inherited_duration: Option<String> = default_duration.map(str::to_string);

        for token in split_melody_tokens(content) {
            let (no_memory, token) = token.strip_prefix('!').map_or((false, token), |token| (true, token));
            if let Some(duration_override) = token.strip_prefix('.') {
                let mut note = notes
                    .last()
                    .cloned()
                    .ok_or_else(|| "Melody dot repeat needs a previous note".to_string())?;
                if !duration_override.is_empty() {
                    let (duration, dotted, tuplet) = MelodyNote::parse_duration_part(duration_override)?;
                    note.duration = duration;
                    note.dotted = dotted;
                    note.tuplet = tuplet;
                    if !no_memory {
                        inherited_duration = Some(duration_override.to_string());
                    }
                } else if !no_memory {
                    inherited_duration = Some(melody_token_duration_suffix(&note.to_string())?);
                }
                note.tie_start = false;
                note.tie_stop = false;
                notes.push(note);
                continue;
            }

            // An inherited duration goes before any trailing tie/slur marks.
            let body = strip_note_marks(token);
            let marks = &token[body.len()..];
            if body.contains("-grace:") {
                return Err(format!(
                    "`{token}`: a grace note is a pitch and its octave (`-grace:B3`), or two (`-grace:B3.C4`)"
                ));
            }
            let token_to_parse = if melody_token_has_duration(token) {
                token.to_string()
            } else if let Some(duration) = &inherited_duration {
                format!("{body}{duration}{marks}")
            } else {
                // No duration written yet and nothing to inherit: default to a
                // quarter note. The `_` keeps it unambiguous for every token
                // shape (scale degrees, `:` octaves, chord-note groups).
                format!("{body}_4{marks}")
            };
            let note = MelodyNote::parse(&token_to_parse)?;
            if !no_memory {
                inherited_duration = Some(melody_token_duration_suffix(&token_to_parse)?);
            }
            notes.push(note);
        }

        let mut melody = Melody {
            notes,
            name: None,
            voice: 0,
            cue,
        };
        if let Some(octave) = default_octave {
            melody.resolve_absolute_octaves_from(0, octave);
        }
        Ok(melody)
    }

    /// Parse a melody block from a string including the m{ } wrapper
    ///
    /// Format: `m{ <notes> }` or `<name> = m{ <notes> }`
    pub fn parse_block(s: &str) -> Result<(Option<String>, Self), String> {
        Self::parse_block_with_default_duration(s, None)
    }

    /// Parse a melody block with an optional inherited starting duration.
    pub fn parse_block_with_default_duration(s: &str, default_duration: Option<&str>) -> Result<(Option<String>, Self), String> {
        Self::parse_block_with_defaults(s, default_duration, None)
    }

    /// Parse a melody block with optional inherited duration and starting octave.
    pub fn parse_block_with_defaults(
        s: &str,
        default_duration: Option<&str>,
        default_octave: Option<u8>,
    ) -> Result<(Option<String>, Self), String> {
        let s = s.trim();

        // Check for variable assignment
        let (name, melody_part) = if let Some(eq_pos) = s.find('=') {
            let name = s[..eq_pos].trim().to_string();
            let rest = s[eq_pos + 1..].trim();
            (Some(name), rest)
        } else {
            (None, s)
        };

        // Parse the m{ } block
        let normalized;
        let melody_part = if let Some(rest) = melody_part.strip_prefix("m {") {
            normalized = format!("m{{{rest}");
            normalized.as_str()
        } else {
            melody_part
        };
        if !melody_part.starts_with("m{") {
            return Err("Melody block must start with m{".to_string());
        }

        let close_brace = melody_part.rfind('}').ok_or("Missing closing brace in melody block")?;

        let content = &melody_part[2..close_brace];
        let mut melody = Self::parse_with_defaults(content, default_duration, default_octave)?;
        melody.name = name.clone();

        Ok((name, melody))
    }
}

/// The degree that is `written` in octave `octave` of C (`Bb`: the flat
/// seventh), by its name and octave in `key`.
fn degree_in(key: &crate::key::Key, written: &str, octave: u8) -> Option<(String, u8)> {
    let place = |name: &str| {
        let letter = name.chars().next()?.to_ascii_uppercase();
        PITCH_CLASS.iter().position(|(natural, _)| natural.starts_with(letter))
    };
    let degree = place(written)?;
    let sounds = key.get_scale_degree(u8::try_from(degree + 1).ok()?)?.semitone;
    // A letter for each degree, so that F sharp's seventh is an E sharp.
    let (letter, natural) = PITCH_CLASS[(place(&key.root().name)? + degree) % 7];
    let own = (i16::from(sounds) - i16::from(natural) + 6).rem_euclid(12) - 6;
    let tonic = i16::from(key.root().semitone);
    let above = (i16::from(sounds) - tonic).rem_euclid(12);
    let tonic = if tonic > 6 { tonic - 12 } else { tonic };
    // The key's own accidental, and the one written.
    let bent = if written.ends_with('n') {
        0
    } else {
        own + i16::from(alteration(written))
    };
    let plain = i16::from(octave) * 12 + tonic + above - own;
    let octave = u8::try_from((plain - i16::from(natural)).div_euclid(12)).ok()?;
    let sign = if bent < 0 { "b" } else { "#" };
    Some((format!("{letter}{}", sign.repeat(usize::from(bent.unsigned_abs()))), octave))
}

fn absolute_pitch_value(pitch_class: i8, octave: u8) -> i16 {
    i16::from(octave) * 12 + i16::from(pitch_class)
}

/// How far a pitch is over the C its octave starts on: a `B#` is all
/// twelve over it, and a `Cb` one under.
fn pitch_class_for_name(name: &str) -> Option<i8> {
    let base_pitch = name.chars().next()?;
    let base_class = PITCH_CLASS.iter().find(|(p, _)| p.starts_with(base_pitch)).map(|(_, c)| *c)?;
    Some(base_class + alteration(name))
}

/// How many semitones the accidentals of a pitch's name move its letter:
/// 1 for `F#`, -2 for `Bbb`.
fn alteration(name: &str) -> i8 {
    name.chars().skip(1).fold(0, |sum, c| match c {
        '#' => sum + 1,
        'b' => sum - 1,
        _ => sum,
    })
}

/// The accidental `chars` is at, put after `pitch`: `#`, `b`, `n`, or a
/// double (`##`, `bb`).
fn take_accidental(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, pitch: &mut String) {
    let Some(first) = chars.next_if(|c| matches!(c, '#' | 'b' | 'n')) else {
        return;
    };
    pitch.push(first);
    if first != 'n'
        && let Some(second) = chars.next_if_eq(&first)
    {
        pitch.push(second);
    }
}

impl Default for Melody {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for Melody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(name) = &self.name {
            write!(f, "{} = ", name)?;
        }
        write!(f, "m{{ {}", if self.cue { "cue " } else { "" })?;
        let notes: Vec<String> = self.notes.iter().map(|n| n.to_string()).collect();
        write!(f, "{}", notes.join(" "))?;
        write!(f, " }}")
    }
}

/// Storage for melody variables
#[derive(Debug, Clone, Default, PartialEq, Facet)]
pub struct MelodyVariables {
    /// Map from variable name to melody
    variables: HashMap<String, Melody>,
}

impl MelodyVariables {
    /// Create new empty variable storage
    pub fn new() -> Self {
        Self { variables: HashMap::new() }
    }

    /// Store a melody variable
    pub fn set(&mut self, name: impl Into<String>, melody: Melody) {
        self.variables.insert(name.into(), melody);
    }

    /// Get a melody variable
    pub fn get(&self, name: &str) -> Option<&Melody> {
        self.variables.get(name)
    }

    /// Check if a variable exists
    pub fn contains(&self, name: &str) -> bool {
        self.variables.contains_key(name)
    }

    /// Get all variable names
    pub fn names(&self) -> impl Iterator<Item = &String> {
        self.variables.keys()
    }

    /// Iterate over all variables
    pub fn iter(&self) -> impl Iterator<Item = (&String, &Melody)> {
        self.variables.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_simple_note() {
        let note = MelodyNote::parse("C_4").unwrap();
        assert_eq!(note.pitch, "C");
        assert_eq!(note.octave, None);
        assert_eq!(note.duration, 4);
        assert!(!note.dotted);
    }

    #[test]
    fn test_parse_note_with_octave() {
        let note = MelodyNote::parse("D5_8").unwrap();
        assert_eq!(note.pitch, "D");
        assert_eq!(note.octave, Some(5));
        assert_eq!(note.duration, 8);
    }

    #[test]
    fn test_parse_note_with_accidental() {
        let note = MelodyNote::parse("F#4_4").unwrap();
        assert_eq!(note.pitch, "F#");
        assert_eq!(note.octave, Some(4));

        let note2 = MelodyNote::parse("Bb3_2").unwrap();
        assert_eq!(note2.pitch, "Bb");
        assert_eq!(note2.octave, Some(3));
    }

    #[test]
    fn test_parse_dotted_note() {
        let note = MelodyNote::parse("G_4.").unwrap();
        assert_eq!(note.pitch, "G");
        assert_eq!(note.duration, 4);
        assert!(note.dotted);
    }

    #[test]
    fn test_parse_rest() {
        let note = MelodyNote::parse("r_4").unwrap();
        assert!(note.is_rest());
        assert_eq!(note.duration, 4);
    }

    #[test]
    fn test_duration_beats() {
        let quarter = MelodyNote::new("C", 4);
        assert_eq!(quarter.duration_beats(), 1.0);

        let eighth = MelodyNote::new("C", 8);
        assert_eq!(eighth.duration_beats(), 0.5);

        let half = MelodyNote::new("C", 2);
        assert_eq!(half.duration_beats(), 2.0);

        let dotted_quarter = MelodyNote::new("C", 4).dotted();
        assert_eq!(dotted_quarter.duration_beats(), 1.5);
    }

    #[test]
    fn test_note_display() {
        // An explicit octave displays in the canonical `:` form, whether it was
        // written with `:` or the legacy bare-digit underscore form.
        let note = MelodyNote::parse("D#:58").unwrap();
        assert_eq!(format!("{}", note), "D#:58");
        let legacy = MelodyNote::parse("D#5_8").unwrap();
        assert_eq!(format!("{}", legacy), "D#:58");

        let dotted = MelodyNote::parse("A_4.").unwrap();
        assert_eq!(format!("{}", dotted), "A4.");
    }

    #[test]
    fn test_parse_melody() {
        let melody = Melody::parse("C_8 D_8 E_4").unwrap();
        assert_eq!(melody.notes.len(), 3);
        assert_eq!(melody.notes[0].pitch, "C");
        assert_eq!(melody.notes[1].pitch, "D");
        assert_eq!(melody.notes[2].pitch, "E");
    }

    #[test]
    fn test_parse_melody_block() {
        let (name, melody) = Melody::parse_block("m{ C_8 D_8 E_4 }").unwrap();
        assert!(name.is_none());
        assert_eq!(melody.notes.len(), 3);
    }

    #[test]
    fn test_parse_melody_block_with_name() {
        let (name, melody) = Melody::parse_block("mainRiff = m{ C_8 D_8 E_4 }").unwrap();
        assert_eq!(name, Some("mainRiff".to_string()));
        assert_eq!(melody.notes.len(), 3);
    }

    #[test]
    fn test_melody_display() {
        let melody = Melody::parse("C_8 D_8 E_4").unwrap();
        assert_eq!(format!("{}", melody), "m{ C8 D8 E4 }");

        let named = melody.with_name("riff");
        assert_eq!(format!("{}", named), "riff = m{ C8 D8 E4 }");
    }

    #[test]
    fn cue_notes_say_so_first_and_are_written_back() {
        let (_, cue) = Melody::parse_block("m{ cue E:48 F:48 G:44 }").unwrap();
        assert!(cue.cue);
        assert_eq!(cue.notes.len(), 3);
        assert_eq!(cue.to_string(), "m{ cue E:48 F:48 G:44 }");
        assert!(!Melody::parse_block("m{ C:44 }").unwrap().1.cue);
    }

    #[test]
    fn test_melody_variables() {
        let mut vars = MelodyVariables::new();

        let melody = Melody::parse("C_4 D_4 E_4").unwrap();
        vars.set("mainRiff", melody);

        assert!(vars.contains("mainRiff"));
        assert!(!vars.contains("otherRiff"));

        let retrieved = vars.get("mainRiff").unwrap();
        assert_eq!(retrieved.notes.len(), 3);
    }

    #[test]
    fn test_melody_total_beats() {
        let melody = Melody::parse("C_4 D_4 E_4 F_4").unwrap();
        assert_eq!(melody.total_beats(), 4.0);

        let melody2 = Melody::parse("C_8 D_8 E_8 F_8").unwrap();
        assert_eq!(melody2.total_beats(), 2.0);
    }

    // New tests for scale degrees, octave modifiers, and relative pitch

    #[test]
    fn a_degree_is_its_note_in_the_key_and_the_line_keeps_its_shape() {
        use crate::key::Key;
        use crate::primitives::MusicalNote;
        let line = |text: &str, key: Key| -> Vec<String> {
            let mut melody = Melody::parse(text).unwrap();
            melody.resolve_absolute_octaves();
            let sounded = melody.notes.iter().map(|note| note.sounded_in(&key));
            sounded
                .flat_map(|note| std::iter::once((note.pitch, note.octave)).chain(note.extra_pitches))
                .map(|(pitch, octave)| format!("{pitch}{}", octave.unwrap()))
                .collect()
        };
        let major = |name: &str| Key::major(MusicalNote::from_string(name).unwrap());
        assert_eq!(line("1_4 3_4 7b_4 4#_4", major("D")), ["D4", "F#4", "C5", "G#4"]);
        assert_eq!(line("1_4 7_4 1_4", major("C")), ["C4", "B3", "C4"]);
        assert_eq!(line("1_4 7_4 1_4", major("D")), ["D4", "C#4", "D4"]);
        assert_eq!(line("1_4 7_4 1_4", major("Bb")), ["Bb3", "A3", "Bb3"]);
        assert_eq!(line("4_4 7n_4", major("G")), ["C4", "F4"]);
        assert_eq!(line("1_4 3_4", Key::minor(MusicalNote::from_string("A").unwrap())), ["A3", "C4"]);
        let sharp_seventh = line("1_4 7#_4 1_4", Key::minor(MusicalNote::from_string("A").unwrap()));
        assert_eq!(sharp_seventh, ["A3", "G#3", "A3"]);
        assert_eq!(line("1_4 1b_4", major("D")), ["D4", "Db4"]);
        assert_eq!(line("1_4 7_4 7n_4", major("F#")), ["F#4", "E#4", "E4"]);
        assert_eq!(line("4_4 4n_4", major("Gb")), ["Cb5", "C5"]);
        assert_eq!(line("<1:4 3:4>2 C_4", major("D")), ["D4", "F#4", "C4"], "a letter is itself");
    }

    #[test]
    fn test_parse_scale_degree() {
        let note = MelodyNote::parse("1_4").unwrap();
        assert_eq!(note.pitch, "C");
        assert_eq!(note.scale_degree, Some(1));
        assert_eq!(note.duration, 4);

        let note = MelodyNote::parse("3_8").unwrap();
        assert_eq!(note.pitch, "E");
        assert_eq!(note.scale_degree, Some(3));

        let note = MelodyNote::parse("5_2").unwrap();
        assert_eq!(note.pitch, "G");
        assert_eq!(note.scale_degree, Some(5));

        let note = MelodyNote::parse("7_4").unwrap();
        assert_eq!(note.pitch, "B");
        assert_eq!(note.scale_degree, Some(7));
    }

    #[test]
    fn test_parse_scale_degree_with_accidental() {
        let note = MelodyNote::parse("3#_4").unwrap();
        assert_eq!(note.pitch, "E#");
        assert_eq!(note.scale_degree, Some(3));

        let note = MelodyNote::parse("7b_8").unwrap();
        assert_eq!(note.pitch, "Bb");
        assert_eq!(note.scale_degree, Some(7));
    }

    #[test]
    fn test_parse_octave_modifier_up() {
        let note = MelodyNote::parse("C'_4").unwrap();
        assert_eq!(note.pitch, "C");
        assert_eq!(note.octave_modifier, OctaveModifier::Up);
        assert_eq!(note.octave, None);

        let note = MelodyNote::parse("D#'_8").unwrap();
        assert_eq!(note.pitch, "D#");
        assert_eq!(note.octave_modifier, OctaveModifier::Up);
    }

    #[test]
    fn test_parse_octave_modifier_down() {
        let note = MelodyNote::parse("G,_4").unwrap();
        assert_eq!(note.pitch, "G");
        assert_eq!(note.octave_modifier, OctaveModifier::Down);
        assert_eq!(note.octave, None);

        let note = MelodyNote::parse("Bb,_2.").unwrap();
        assert_eq!(note.pitch, "Bb");
        assert_eq!(note.octave_modifier, OctaveModifier::Down);
        assert!(note.dotted);
    }

    #[test]
    fn test_scale_degree_with_octave_modifier() {
        let note = MelodyNote::parse("3'_4").unwrap();
        assert_eq!(note.pitch, "E");
        assert_eq!(note.scale_degree, Some(3));
        assert_eq!(note.octave_modifier, OctaveModifier::Up);

        let note = MelodyNote::parse("5,_8").unwrap();
        assert_eq!(note.pitch, "G");
        assert_eq!(note.scale_degree, Some(5));
        assert_eq!(note.octave_modifier, OctaveModifier::Down);
    }

    #[test]
    fn test_pitch_class() {
        let c = MelodyNote::new("C", 4);
        assert_eq!(c.pitch_class(), Some(0));

        let d = MelodyNote::new("D", 4);
        assert_eq!(d.pitch_class(), Some(2));

        let fsharp = MelodyNote::new("F#", 4);
        assert_eq!(fsharp.pitch_class(), Some(6)); // F=5, +1 for sharp

        let bb = MelodyNote::new("Bb", 4);
        assert_eq!(bb.pitch_class(), Some(10)); // B=11, -1 for flat

        let rest = MelodyNote::rest(4);
        assert_eq!(rest.pitch_class(), None);
    }

    #[test]
    fn test_resolve_octave_closest() {
        // C4 -> D should stay in octave 4 (close)
        let d = MelodyNote::new("D", 4);
        assert_eq!(d.resolve_octave(0, 4), 4);

        // C4 -> B should go down to octave 3 (B is closer below)
        let b = MelodyNote::new("B", 4);
        assert_eq!(b.resolve_octave(0, 4), 3);

        // G4 -> A should stay in octave 4 (close)
        let a = MelodyNote::new("A", 4);
        assert_eq!(a.resolve_octave(7, 4), 4); // G = pitch class 7
    }

    #[test]
    fn test_resolve_octave_with_modifier() {
        // C4 -> D' should go to octave 5 (up modifier)
        let d_up = MelodyNote::new("D", 4).with_octave_modifier(OctaveModifier::Up);
        assert_eq!(d_up.resolve_octave(0, 4), 5);

        // C4 -> D, should go to octave 3 (down modifier)
        let d_down = MelodyNote::new("D", 4).with_octave_modifier(OctaveModifier::Down);
        assert_eq!(d_down.resolve_octave(0, 4), 3);
    }

    #[test]
    fn test_resolve_octave_explicit_overrides() {
        // Explicit octave ignores relative calculation
        let note = MelodyNote::new("D", 4).with_octave(6);
        assert_eq!(note.resolve_octave(0, 4), 6);
    }

    #[test]
    fn test_display_with_octave_modifier() {
        let note = MelodyNote::parse("C'_4").unwrap();
        assert_eq!(format!("{}", note), "C'4");

        let note = MelodyNote::parse("D,_8").unwrap();
        assert_eq!(format!("{}", note), "D,8");
    }

    #[test]
    fn test_display_scale_degree() {
        let note = MelodyNote::parse("3_4").unwrap();
        assert_eq!(format!("{}", note), "3_4");

        let note = MelodyNote::parse("5#'_8").unwrap();
        assert_eq!(format!("{}", note), "5#'_8");
    }

    #[test]
    fn test_melody_with_mixed_notation() {
        let melody = Melody::parse("C_4 3_8 G'_8 1,_4").unwrap();
        assert_eq!(melody.notes.len(), 4);
        assert_eq!(melody.notes[0].pitch, "C");
        assert_eq!(melody.notes[1].pitch, "E");
        assert_eq!(melody.notes[1].scale_degree, Some(3));
        assert_eq!(melody.notes[2].pitch, "G");
        assert_eq!(melody.notes[2].octave_modifier, OctaveModifier::Up);
        assert_eq!(melody.notes[3].pitch, "C");
        assert_eq!(melody.notes[3].octave_modifier, OctaveModifier::Down);
    }

    #[test]
    fn test_parse_bare_lilypond_style_and_triplets() {
        let melody = Melody::parse("G2 r4t F#4t F4t").unwrap();
        assert_eq!(melody.notes.len(), 4);
        assert_eq!(melody.notes[0].pitch, "G");
        assert_eq!(melody.notes[0].duration, 2);
        assert!(melody.notes[0].tuplet.is_none());
        assert!(melody.notes[1].is_rest());
        assert_eq!(melody.notes[1].duration, 4);
        assert_eq!(melody.notes[1].tuplet, Some(TupletRatio::TRIPLET));
        assert_eq!(format!("{}", melody), "m{ G2 r4t F#4t F4t }");
        assert!((melody.total_beats() - 4.0).abs() < 0.0001);
    }

    #[test]
    fn test_colon_octave_forms() {
        // `:` introduces the octave; a duration may follow it directly (`C:48`)
        // or after an underscore (`C:4_8`).
        for s in ["C:48", "C:4_8"] {
            let note = MelodyNote::parse(s).unwrap();
            assert_eq!(note.octave, Some(4), "{s}");
            assert_eq!(note.duration, 8, "{s}");
        }
        // Octave-only notes inherit the running duration inside a block.
        let melody = Melody::parse("C:48 D:4 E:4").unwrap();
        assert_eq!(melody.notes.len(), 3);
        for (note, oct) in melody.notes.iter().zip([4, 4, 4]) {
            assert_eq!(note.octave, Some(oct));
            assert_eq!(note.duration, 8); // inherited from C:48
        }
        // Per-note octaves inside a chord-note group.
        let group = MelodyNote::parse("<C:3 E:4>8").unwrap();
        assert_eq!(group.octave, Some(3));
        assert_eq!(group.extra_pitches[0], ("E".to_string(), Some(4)));
    }

    #[test]
    fn test_parenthesised_octave_is_rejected() {
        // The retired `C(4)` syntax is no longer an octave.
        assert!(MelodyNote::parse("C(4)8").is_err());
    }

    #[test]
    fn test_unspecified_duration_defaults_to_quarter() {
        // With no duration written and none to inherit, notes are quarter notes.
        let melody = Melody::parse("C D E F").unwrap();
        assert_eq!(melody.notes.len(), 4);
        for note in &melody.notes {
            assert_eq!(note.duration, 4);
            assert!(!note.dotted && note.tuplet.is_none());
        }
        // The default applies until an explicit duration takes over and sticks.
        let melody = Melody::parse("C D E8 F").unwrap();
        assert_eq!(melody.notes[0].duration, 4); // default quarter
        assert_eq!(melody.notes[1].duration, 4);
        assert_eq!(melody.notes[2].duration, 8); // explicit eighth
        assert_eq!(melody.notes[3].duration, 8); // inherits the eighth
        // Octave-only notes and chord groups default too.
        assert_eq!(Melody::parse("C:4").unwrap().notes[0].duration, 4);
        assert_eq!(Melody::parse("<C E G>").unwrap().notes[0].duration, 4);
        // Scale degrees as well.
        assert_eq!(Melody::parse("1 2 3").unwrap().notes[0].duration, 4);
    }

    #[test]
    fn test_melody_chord_note_group() {
        let melody = Melody::parse("<F# 'C#>4.").unwrap();
        assert_eq!(melody.notes.len(), 1);
        let note = &melody.notes[0];
        assert_eq!(note.pitch, "F#");
        assert_eq!(note.duration, 4);
        assert!(note.dotted);
        assert_eq!(note.extra_pitches, vec![("C#".to_string(), None)]);
        assert_eq!(note.extra_pitch_modifiers, vec![OctaveModifier::Up]);
        assert_eq!(format!("{}", melody), "m{ <F# 'C#>4. }");
    }

    #[test]
    fn a_slur_may_open_before_its_first_note() {
        let before = Melody::parse("(C:44 D:48 E:48) F:44").unwrap();
        let after = Melody::parse("C:44( D:48 E:48) F:44").unwrap();
        assert_eq!(before, after);
        assert_eq!(before.to_string(), after.to_string());
        assert!(before.notes[0].slur_start && before.notes[2].slur_stop);
    }

    #[test]
    fn a_beam_by_hand_opens_and_closes_on_its_notes() {
        let melody = Melody::parse("C:48[ D:48 E:48)] F:48[] <G:4 B:4>8[ A:48]").unwrap();
        assert_eq!(melody, Melody::parse("[C:48 D:48 E:48]) [F:48] [<G:4 B:4>8 A:48]").unwrap());
        assert_eq!(
            beams(melody.notes.iter().map(|note| (note.beam_start, note.beam_stop))),
            [(0, 2), (3, 3), (4, 5)]
        );
        assert_eq!(
            melody.to_string(),
            Melody::parse(melody.to_string().trim_start_matches("m{").trim_end_matches('}'))
                .unwrap()
                .to_string()
        );
        assert!(melody.to_string().contains("E:48)] F:48[]"), "{melody}");
        // One end alone is none.
        assert!(beams([(true, false), (false, false)]).is_empty() && beams([(false, true)]).is_empty());
    }

    #[test]
    fn a_printed_chord_of_notes_reads_back() {
        for text in ["<G:4 B:4 D:5>4", "<G B' D''>8", "<C, E G>2.", "<Bb:3 F#:4>8t"] {
            let melody = Melody::parse(text).unwrap();
            let printed = melody.to_string();
            let inside = printed.trim_start_matches("m{").trim_end_matches('}');
            assert_eq!(Melody::parse(inside).expect(inside), melody, "{text} was printed as {inside}");
        }
    }

    #[test]
    fn slurs_on_chord_notes() {
        let melody = Melody::parse("<G:4 B:4 D:5>4( <A:4 C:5 E:5>4 <B:4 D:5 G:5>2)").unwrap();
        assert!(melody.notes[0].slur_start);
        assert!(melody.notes[2].slur_stop);
        assert_eq!(melody.notes[0].extra_pitches.len(), 2);
    }

    #[test]
    fn articulations_parse_and_print() {
        let melody = Melody::parse("E:48-. G:48-> C:54--( D:44-.)").unwrap();
        let arts: Vec<Vec<String>> = melody.notes.iter().map(|n| n.articulations.clone()).collect();
        assert_eq!(
            arts,
            vec![
                vec!["staccato".to_string()],
                vec!["accent".into()],
                vec!["tenuto".into()],
                vec!["staccato".into()]
            ]
        );
        assert!(melody.notes[2].slur_start && melody.notes[3].slur_stop);
        assert_eq!(melody.notes[0].duration, 8);
        let printed: Vec<String> = melody.notes.iter().map(ToString::to_string).collect();
        assert_eq!(printed, vec!["E:48-.", "G:48->", "C:54--(", "D:44-.)"]);
    }

    #[test]
    fn slur_marks_parse_and_print() {
        let melody = Melody::parse("E:48( G:48 C:54) D:44~( ~D:44)").unwrap();
        let marks: Vec<(bool, bool, bool, bool)> = melody
            .notes
            .iter()
            .map(|n| (n.slur_start, n.slur_stop, n.tie_start, n.tie_stop))
            .collect();
        assert_eq!(
            marks,
            vec![
                (true, false, false, false),
                (false, false, false, false),
                (false, true, false, false),
                (true, false, true, false),
                (false, true, false, true),
            ]
        );
        let again = Melody::parse(&melody.notes.iter().map(ToString::to_string).collect::<Vec<_>>().join(" ")).unwrap();
        assert_eq!(
            again.notes.iter().map(|n| (n.slur_start, n.slur_stop)).collect::<Vec<_>>(),
            melody.notes.iter().map(|n| (n.slur_start, n.slur_stop)).collect::<Vec<_>>()
        );
    }

    #[test]
    fn tie_markers_with_absolute_octaves() {
        let melody = Melody::parse("A:44 B:48~ ~B:48 C#:52").unwrap();
        let ties: Vec<(bool, bool)> = melody.notes.iter().map(|n| (n.tie_start, n.tie_stop)).collect();
        assert_eq!(ties, vec![(false, false), (true, false), (false, true), (false, false)]);
    }

    #[test]
    fn test_melody_tie_markers() {
        let melody = Melody::parse("<D 'D>2.~ ~<D 'D>2.~ ~<D 'D>4.").unwrap();
        assert!(melody.notes[0].tie_start);
        assert!(!melody.notes[0].tie_stop);
        assert!(melody.notes[1].tie_start);
        assert!(melody.notes[1].tie_stop);
        assert!(!melody.notes[2].tie_start);
        assert!(melody.notes[2].tie_stop);
        assert_eq!(format!("{}", melody), "m{ <D 'D>2.~ ~<D 'D>2.~ ~<D 'D>4. }");
    }

    #[test]
    fn test_melody_duration_memory_with_one_time_override() {
        let melody = Melody::parse("F#8. C# !Eb4 Bb").unwrap();

        assert_eq!(melody.notes[0].duration, 8);
        assert!(melody.notes[0].dotted);
        assert_eq!(melody.notes[1].duration, 8);
        assert!(melody.notes[1].dotted);
        assert_eq!(melody.notes[2].duration, 4);
        assert!(!melody.notes[2].dotted);
        assert_eq!(melody.notes[3].duration, 8);
        assert!(melody.notes[3].dotted);
    }

    #[test]
    fn test_melody_duration_memory_keeps_underscore_form() {
        let melody = Melody::parse("C#:32.~ ~C#:3 ~C#:3 ~C#:34. G#:3").unwrap();

        assert_eq!(melody.notes[0].octave, Some(3));
        assert_eq!(melody.notes[0].duration, 2);
        assert!(melody.notes[0].dotted);
        assert_eq!(melody.notes[1].octave, Some(3));
        assert_eq!(melody.notes[1].duration, 2);
        assert!(melody.notes[1].dotted);
        assert_eq!(melody.notes[2].octave, Some(3));
        assert_eq!(melody.notes[2].duration, 2);
        assert!(melody.notes[2].dotted);
        assert_eq!(melody.notes[3].octave, Some(3));
        assert_eq!(melody.notes[3].duration, 4);
        assert!(melody.notes[3].dotted);
        assert_eq!(melody.notes[4].octave, Some(3));
        assert_eq!(melody.notes[4].duration, 4);
        assert!(melody.notes[4].dotted);
    }

    #[test]
    fn test_melody_colon_absolute_octave_round_trips() {
        let melody = Melody::parse("C#:38. D#:4").unwrap();

        assert_eq!(melody.notes[0].octave, Some(3));
        assert_eq!(melody.notes[1].octave, Some(4));
        assert_eq!(melody.notes[1].duration, 8);
        assert!(melody.notes[1].dotted);
        assert_eq!(format!("{}", melody), "m{ C#:38. D#:48. }");
    }

    #[test]
    fn test_melody_resolves_absolute_octaves_and_chord_notes() {
        let melody = Melody::parse_with_defaults("<F# C#>8. <G# D#>", None, Some(2)).unwrap();

        assert_eq!(melody.notes[0].octave, Some(2));
        assert_eq!(melody.notes[0].extra_pitches[0], ("C#".to_string(), Some(3)));
        assert_eq!(melody.notes[1].octave, Some(2));
        assert_eq!(melody.notes[1].extra_pitches[0], ("D#".to_string(), Some(3)));
    }

    #[test]
    fn test_melody_chord_note_group_resolves_low_to_high() {
        let melody = Melody::parse_with_defaults("<F# C# E A>8.", None, Some(2)).unwrap();

        assert_eq!(melody.notes[0].octave, Some(2));
        assert_eq!(melody.notes[0].extra_pitches[0], ("C#".to_string(), Some(3)));
        assert_eq!(melody.notes[0].extra_pitches[1], ("E".to_string(), Some(3)));
        assert_eq!(melody.notes[0].extra_pitches[2], ("A".to_string(), Some(3)));
    }

    #[test]
    fn test_melody_chord_note_group_accepts_block_octave_modifier() {
        let melody = Melody::parse(",<F# ''C#>8.").unwrap();

        assert_eq!(melody.notes[0].octave_modifier, OctaveModifier::Down);
        assert_eq!(melody.notes[0].extra_pitch_modifiers[0], OctaveModifier::Up);
        assert_eq!(format!("{}", melody), "m{ <F#, 'C#>8. }");
    }

    #[test]
    fn test_melody_chord_note_group_repeated_pitch_resolves_above() {
        let melody = Melody::parse_with_defaults("<F# F#>8.", None, Some(2)).unwrap();

        assert_eq!(melody.notes[0].octave, Some(2));
        assert_eq!(melody.notes[0].extra_pitches[0], ("F#".to_string(), Some(3)));
    }

    #[test]
    fn test_melody_dot_repeat_can_override_duration() {
        let melody = Melody::parse("<Dn 'Dn>4. .8 . .").unwrap();

        assert_eq!(melody.notes.len(), 4);
        assert_eq!(melody.notes[0].duration, 4);
        assert!(melody.notes[0].dotted);
        for note in &melody.notes[1..] {
            assert_eq!(note.pitch, "Dn");
            assert_eq!(note.duration, 8);
            assert!(!note.dotted);
            assert_eq!(note.extra_pitches, vec![("Dn".to_string(), None)]);
            assert_eq!(note.extra_pitch_modifiers, vec![OctaveModifier::Up]);
        }
    }

    #[test]
    fn test_melody_chord_note_group_applies_inner_marker_after_ascending_resolution() {
        let melody = Melody::parse_with_defaults("<F# 'C#>8.", None, Some(2)).unwrap();

        assert_eq!(melody.notes[0].octave, Some(2));
        assert_eq!(melody.notes[0].extra_pitches[0], ("C#".to_string(), Some(4)));
    }

    #[test]
    fn test_melody_chord_note_group_comma_can_go_down_after_ascending_resolution() {
        let melody = Melody::parse_with_defaults("<F# ,C#>8.", None, Some(2)).unwrap();

        assert_eq!(melody.notes[0].octave, Some(2));
        assert_eq!(melody.notes[0].extra_pitches[0], ("C#".to_string(), Some(2)));
    }

    #[test]
    fn test_invalid_scale_degree() {
        assert!(MelodyNote::parse("0_4").is_err());
        assert!(MelodyNote::parse("8_4").is_err());
        assert!(MelodyNote::parse("9_4").is_err());
    }
}
