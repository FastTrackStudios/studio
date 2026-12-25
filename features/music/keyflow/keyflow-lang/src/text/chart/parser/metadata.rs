//! Metadata parsing for charts
//!
//! Handles parsing of chart metadata including title, artist, tempo,
//! time signature, key, and settings.

use super::ChartParser;
use crate::text::key::Key;
use crate::text::metadata::SongMetadata;
use crate::text::time::{Tempo, TimeSignature};

// region:    --- Metadata Parsing

impl<'a> ChartParser<'a> {
    /// Phase 1: Parse metadata
    pub(super) fn parse_metadata(&mut self, lines: &[&str], start_idx: usize) -> Result<usize, String> {
        let mut idx = start_idx;

        // Skip empty lines and parse settings
        while idx < lines.len() {
            if lines[idx].is_empty() {
                idx += 1;
                continue;
            }

            if let Some((name, value)) = Self::parse_alias_declaration(lines[idx]) {
                self.aliases.insert(name, value);
                idx += 1;
                continue;
            }

            // Check for settings (lines starting with /)
            if lines[idx].starts_with('\\') {
                self.parse_setting(lines[idx])?;
                idx += 1;
                continue;
            }

            break;
        }

        if idx >= lines.len() {
            return Ok(idx);
        }

        let first_line = lines[idx].trim();

        // Check if this looks like music content rather than a title:
        // - Section markers (VS, CH, [SOLO], etc.)
        // - Pure metadata line (just time sig and/or key, no title-like text)
        // - Chord content (starts with chord symbols)
        if Self::looks_like_section_marker(first_line) {
            // No title, jump straight to sections
            return Ok(idx);
        }

        // `1999`, `22`: a song's name, not its tempo or its first degree.
        let number = first_line.len() > 1 && first_line.parse::<u32>().is_ok_and(|n| !(40..=400).contains(&n));

        if !number && Self::looks_like_pure_metadata_line(first_line) {
            // No title, just metadata like "4/4 #G"
            self.parse_metadata_line(first_line)?;
            idx += 1;
            return self.continue_metadata_parsing(lines, idx);
        }

        if !number && Self::looks_like_chord_content(first_line) {
            // No title, starts with chords
            return Ok(idx);
        }

        // A line that OPENS with a dash is the writer, not the song:
        // `- Cody Wright` credits somebody and names nothing. The
        // general splitter looks for " - " as a separator between two
        // halves, so with nothing on its left it kept the whole line —
        // dash included — as the title.
        //
        // Handled here rather than in `parse_title_artist_subtitle`,
        // which lives in chord-chart over in the `daw` repo; this is a
        // keyflow-text reading of a keyflow line, and it does not need a
        // cross-repo tag bump to say so.
        if let Some(rest) = first_line.strip_prefix('-') {
            let credited = rest.trim();
            if !credited.is_empty() {
                self.metadata.artist = Some(credited.to_string());
                idx += 1;
                return self.continue_metadata_parsing(lines, idx);
            }
        }

        // First non-empty line is typically "Title - Artist" or "Title (Subtitle) - Artist"
        let (title, artist, subtitle) = SongMetadata::parse_title_artist_subtitle(first_line);
        self.metadata.title = title;
        self.metadata.artist = artist;
        self.metadata.subtitle = subtitle;
        idx += 1;

        // Skip empty lines and parse more settings
        while idx < lines.len() {
            if lines[idx].is_empty() {
                idx += 1;
                continue;
            }

            if let Some((name, value)) = Self::parse_alias_declaration(lines[idx]) {
                self.aliases.insert(name, value);
                idx += 1;
                continue;
            }

            // Check for settings (lines starting with /)
            if lines[idx].starts_with('\\') {
                self.parse_setting(lines[idx])?;
                idx += 1;
                continue;
            }

            // The transcriber credit may sit among the directives, in any
            // order with them (`\title` after it is common).
            if let Some(name) = Self::transcriber_of(lines[idx].trim()) {
                if !name.is_empty() {
                    self.metadata.transcriber = Some(name.to_string());
                }
                idx += 1;
                continue;
            }

            break;
        }

        // Check for "Transcribed By X" line (before metadata line). The
        // name is a credit, printed above the page footer; it is not the
        // subtitle (it used to overwrite one written in parentheses).
        if idx < lines.len() {
            let line = lines[idx].trim();
            if let Some(name) = Self::transcriber_of(line) {
                if !name.is_empty() {
                    self.metadata.transcriber = Some(name.to_string());
                }
                idx += 1;
            } else if !Self::looks_like_metadata_line(line)
                && !line.is_empty()
                && !Self::looks_like_chord_content(line)
                // ...and it is not the first SECTION header. Without this,
                // a chart that has a title but no metadata line loses its
                // first section: `My Song` / `VS` / `G C Em D` read `VS`
                // as the subtitle, and the music then landed in an
                // implicit Intro instead of the Verse the author wrote.
                // A metadata line of any kind masked it, which is why it
                // survived — every chart in the guide and the test corpus
                // has one.
                && !Self::looks_like_section_marker(line)
                && !Self::opens_with_music(line)
            {
                // If the line doesn't look like metadata (no bpm, time sig, key),
                // and doesn't look like chord content, treat it as a subtitle/transcriber line
                if self.metadata.subtitle.is_none() {
                    self.metadata.subtitle = Some(line.to_string());
                    idx += 1;
                }
            }
        }

        // One more line of words between the subtitle and the metadata line
        // is the part's name: stopping at it would lose the song's key,
        // tempo and meter.
        if let [words, next, ..] = &lines[idx.min(lines.len())..] {
            let words = words.trim();
            if !words.is_empty()
                && Self::looks_like_metadata_line(next)
                && !Self::looks_like_metadata_line(words)
                && !Self::looks_like_section_marker(words)
                && !Self::looks_like_chord_content(words)
                && !Self::opens_with_music(words)
            {
                self.metadata.part_name = Some(words.to_string());
                idx += 1;
            }
        }

        // Next line might be "120bpm 4/4 #G" (tempo, time sig, key)
        if idx < lines.len() {
            let line = lines[idx];
            if Self::looks_like_metadata_line(line) {
                self.parse_metadata_line(line)?;
                idx += 1;
            }
        }

        // Skip empty lines and parse settings/chord assignments after metadata line
        while idx < lines.len() {
            if lines[idx].is_empty() {
                idx += 1;
                continue;
            }

            if let Some((name, value)) = Self::parse_alias_declaration(lines[idx]) {
                self.aliases.insert(name, value);
                idx += 1;
                continue;
            }

            // Check for settings (lines starting with /)
            if lines[idx].starts_with('\\') {
                self.parse_setting(lines[idx])?;
                idx += 1;
                continue;
            }

            // Check for global chord assignments (e.g., "Cm = Cm7b5")
            if let Some((basic, full)) = Self::parse_chord_assignment(lines[idx]) {
                self.chord_memory.add_global_assignment(&basic, &full);
                idx += 1;
                continue;
            }

            break;
        }

        // Check for version (V1, V2, etc.) or part name on the next line
        if idx < lines.len() {
            let line = lines[idx].trim();
            let line_upper = line.to_uppercase();

            // Check for version pattern: V1, V2, V3, etc.
            if let Some(version) = Self::parse_version_string(&line_upper) {
                self.metadata.version = Some(version);
                idx += 1;
            } else if !line.is_empty()
                && !line.starts_with("<<")
                && !Self::looks_like_section_marker(line)
                && !Self::looks_like_chord_content(line)
                && !Self::opens_with_music(line)
            {
                // If it's not a section marker or chord content, treat it as part name
                self.metadata.part_name = Some(line.to_string());
                idx += 1;

                // Check if next line is a version
                if idx < lines.len() {
                    let next_line = lines[idx].trim().to_uppercase();
                    if let Some(version) = Self::parse_version_string(&next_line) {
                        self.metadata.version = Some(version);
                        idx += 1;
                    }
                }
            }
        }

        Ok(idx)
    }

    /// Check if a line looks like metadata (contains tempo, time sig, or key)
    pub(super) fn looks_like_metadata_line(line: &str) -> bool {
        let line = line.trim();
        let says = |known: fn(&str) -> bool| line.split_whitespace().any(known);
        let meter = says(|word| Self::parse_time_signature(word).is_some_and(|(_, value)| value.is_power_of_two()));
        let tempo = line.to_lowercase().contains("bpm") || says(|word| word.contains('=') && Tempo::parse_text(word).is_some());
        // `bridge 4` and `BR 8 #G` are headings.
        if !tempo && !meter && Self::looks_like_section_marker(line) {
            return false;
        }
        // Chords have flats, sharps and slashes too (`C/E Bb F#m`, `1 5/7 6m`,
        // with no meter line over them): a line of them is music, unless it
        // says a tempo or a meter.
        let mut letters = line.chars();
        let degree =
            matches!(letters.next(), Some('1'..='7')) && !letters.next().is_some_and(|c| c.is_ascii_digit() || matches!(c, '/' | '.'));
        let chords = (degree || line.starts_with(|c: char| c == '|' || matches!(c, 'A'..='G'))) && Self::looks_like_chord_content(line);
        if chords && !tempo && (degree || !meter) {
            return false;
        }
        let key = says(|word| word.starts_with(['#', 'b']) && word.len() <= 6 && Key::parse(word).is_ok());
        let only_clefs = !line.is_empty() && line.split_whitespace().all(|word| Self::clef_keyword(word).is_some());
        tempo || meter || key || only_clefs
    }

    /// Whether the first line under a title is already music: a push, a
    /// barline, a melody, a rest, or a cue with chords after it.
    fn opens_with_music(line: &str) -> bool {
        if let Some((_, after)) = line.strip_prefix('"').and_then(|rest| rest.split_once('"')) {
            return !after.trim().is_empty() && (Self::looks_like_chord_content(after) || Self::opens_with_music(after.trim()));
        }
        let first = line.split_whitespace().next().unwrap_or_default();
        let rest = first
            .strip_prefix(['r', 's', 'R'])
            .is_some_and(|length| length.starts_with(|c: char| c.is_ascii_digit()));
        rest || line.contains('|')
            || line.starts_with(['\'', '>', '$'])
            || line.starts_with("m{")
            || line.starts_with("m {")
            || line.starts_with("!T")
    }

    /// Parse a version string like "V1", "V2", etc.
    /// Returns the version number if valid, None otherwise.
    pub(super) fn parse_version_string(s: &str) -> Option<u8> {
        let s = s.trim();
        if s.starts_with('V') && s.len() >= 2 {
            s[1..].parse::<u8>().ok()
        } else {
            None
        }
    }

    /// Check if a line looks like a section marker (e.g., "VS 16", "CH", "Intro 4", "[SOLO] 8")
    ///
    /// A section marker is a line that consists of:
    /// - Just a section type: "VS", "Chorus"
    /// - Section type + number/expression: "VS 8", "Chorus 4+1"
    /// - Custom section: "[SOLO]", "[SOLO] 8"
    ///
    /// NOT a title that happens to start with a word that matches a section type.
    pub(super) fn looks_like_section_marker(line: &str) -> bool {
        use crate::text::sections::SectionType;

        let trimmed = line.trim();
        if trimmed.is_empty() {
            return false;
        }

        // Bracketed custom section, e.g. "[SOLO]" / "[SOLO] 8".
        if trimmed.starts_with('[') && trimmed.contains(']') {
            return true;
        }

        // Inline-content forms put the chords after a `:` or `,`
        // (e.g. "VS 8: Cm Fm", "intro, Cm"); the marker is the part before it.
        let mark = |mark| super::sections::marks_outside_notes(trimmed, mark).next();
        let marker = match mark(':').into_iter().chain(mark(',')).min() {
            Some(i) => trimmed[..i].trim(),
            None => trimmed,
        };
        if marker.is_empty() {
            return false;
        }

        // `pre`/`post` with a bar count (`PRE 2`) take their own path in the
        // section parser rather than the header parser; recognise them the
        // same way, or a chart that opens on one loses the header.
        let lower = marker.to_lowercase();
        let mut words = lower.split_whitespace();
        if matches!(words.next(), Some("pre" | "post"))
            && words.next().is_some_and(|count| count.parse::<usize>().is_ok())
            && words.next().is_none()
        {
            return true;
        }

        // Defer to the authoritative section-header parser, so sub-labels
        // (`CH 3A 4`), measure expressions, quoted comments, key changes
        // (`BR 8 #G`), and pre-/post- sections are recognised exactly as they
        // are when the section is really parsed — no second, drifting copy.
        SectionType::parse_with_measure_count(marker).is_some()
    }

    /// A clef keyword: `treble`, `bass`, `alto`, `tenor`, `perc` (and the
    /// `g-clef` / `f-clef` spellings).
    pub(super) fn clef_keyword(word: &str) -> Option<crate::text::chart::ChartClef> {
        match word.to_ascii_lowercase().as_str() {
            "treble" | "g-clef" => Some(crate::text::chart::ChartClef::Treble),
            "bass" | "f-clef" => Some(crate::text::chart::ChartClef::Bass),
            "alto" => Some(crate::text::chart::ChartClef::Alto),
            "tenor" => Some(crate::text::chart::ChartClef::Tenor),
            "perc" | "percussion" => Some(crate::text::chart::ChartClef::Percussion),
            _ => None,
        }
    }

    /// Parse a metadata line (e.g., "120bpm 4/4 #G")
    pub(super) fn parse_metadata_line(&mut self, line: &str) -> Result<(), String> {
        let parts: Vec<&str> = line.split_whitespace().collect();

        for part in parts {
            // Clef keyword (e.g. `64 BPM #E 4/4 bass`). Checked first so `bass`
            // isn't mistaken for a B-flat key token.
            if let Some(clef) = match part.to_ascii_lowercase().as_str() {
                "treble" | "g-clef" => Some(crate::text::chart::ChartClef::Treble),
                "bass" | "f-clef" => Some(crate::text::chart::ChartClef::Bass),
                "alto" => Some(crate::text::chart::ChartClef::Alto),
                "tenor" => Some(crate::text::chart::ChartClef::Tenor),
                "perc" | "percussion" => Some(crate::text::chart::ChartClef::Percussion),
                _ => None,
            } {
                self.initial_clef = Some(clef);
                continue;
            }

            // Try tempo
            if let Some(tempo) = Tempo::parse_text(part) {
                self.tempo = Some(tempo);
                continue;
            }

            // Try time signature
            if part.contains('/')
                && let Some((num, den)) = Self::parse_time_signature(part)
            {
                let time_signature = TimeSignature::new(num as u32, den as u32);
                self.time_signature = Some(time_signature);
                if self.initial_time_signature.is_none() {
                    self.initial_time_signature = Some(time_signature);
                }
                continue;
            }

            // Try key signature
            if (part.starts_with('#') || part.starts_with('b'))
                && let Ok(key) = Key::parse(part)
            {
                self.current_key = Some(key.clone());
                self.initial_key = Some(key);
                continue;
            }
        }

        Ok(())
    }

    /// Parse time signature (e.g., "4/4", "6/8")
    pub(super) fn parse_time_signature(s: &str) -> Option<(u8, u8)> {
        let parts: Vec<&str> = s.split('/').collect();
        if parts.len() == 2 {
            let num = parts[0].parse::<u8>().ok()?;
            let den = parts[1].parse::<u8>().ok()?;
            // `0/4`, half typed, is no meter.
            (num > 0 && den > 0).then_some((num, den))
        } else {
            None
        }
    }

    /// Parse a directive line (e.g. `\SMART_REPEATS=true`).
    /// `Transcribed By Cody Wright` / `Transcribed by: Cody Wright` (any
    /// case) → `Cody Wright`.
    pub(super) fn transcriber_of(line: &str) -> Option<&str> {
        const PREFIX: &str = "transcribed by";
        let head = line.get(..PREFIX.len())?;
        if !head.eq_ignore_ascii_case(PREFIX) {
            return None;
        }
        let rest = &line[PREFIX.len()..];
        // `Transcribed Byron` is not a credit.
        if !(rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace() || c == ':')) {
            return None;
        }
        Some(rest.trim_start_matches(':').trim())
    }

    /// The text of `\title "…"` / `\subtitle "…"`: quotes optional.
    fn directive_text(value: &str) -> String {
        let v = value.trim();
        v.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(v).to_string()
    }

    pub(super) fn parse_setting(&mut self, line: &str) -> Result<(), String> {
        if let Some((name, value)) = Self::parse_alias_declaration(line) {
            self.aliases.insert(name, value);
            return Ok(());
        }

        // `\title "Joy To The World (Unspeakable Joy)"`: the title exactly as
        // written, parentheses and all — the title line reads `(…)` as a
        // subtitle. A subtitle the new title already carries in parentheses
        // is dropped; any other (or a `\subtitle`) stays.
        let trimmed = line.trim();
        if let Some(value) = trimmed.strip_prefix("\\title ").or_else(|| trimmed.strip_prefix("\\Title ")) {
            let title = Self::directive_text(value);
            if !title.is_empty() {
                if let Some(sub) = &self.metadata.subtitle {
                    let inner = format!("({})", sub.to_lowercase());
                    if title.to_lowercase().contains(&inner) {
                        self.metadata.subtitle = None;
                    }
                }
                self.metadata.title = Some(title);
            }
            return Ok(());
        }
        if let Some(value) = trimmed.strip_prefix("\\subtitle ").or_else(|| trimmed.strip_prefix("\\Subtitle ")) {
            let subtitle = Self::directive_text(value);
            self.metadata.subtitle = (!subtitle.is_empty()).then_some(subtitle);
            return Ok(());
        }

        // `\part "Alto sax"`: whose part it is, over the page's left corner.
        if let Some(value) = trimmed.strip_prefix("\\part ").or_else(|| trimmed.strip_prefix("\\Part ")) {
            let part = Self::directive_text(value);
            self.metadata.part_name = (!part.is_empty()).then_some(part);
            return Ok(());
        }

        // A top-level `\Duration` (before any section) sets a chart-wide default
        // duration applied to every section unless that section overrides it.
        let trimmed = line.trim();
        if let Some(value) = trimmed.strip_prefix("\\duration ").or_else(|| trimmed.strip_prefix("\\Duration ")) {
            self.default_duration = Some(value.trim().to_string());
            return Ok(());
        }

        // `\progression G B C Cm` — the chords a section falls back to when it
        // names none and has nothing to recall. A song like *Creep* is four
        // chords and a form; this lets the chart be the form.
        if let Some(value) = trimmed
            .strip_prefix("\\progression ")
            .or_else(|| trimmed.strip_prefix("\\Progression "))
        {
            let value = value.trim();
            if !value.is_empty() {
                self.default_progression = Some(value.to_string());
            }
            return Ok(());
        }

        self.settings.parse_setting_line(line)
    }

    /// Parse a global chord assignment line (e.g., "Cm = Cm7b5", "C = Cmaj7")
    ///
    /// These assignments define chord memory that applies to all sections.
    /// Format: `BasicChord = FullChord` where both must look like chord symbols.
    ///
    /// Returns `Some((basic_chord, full_chord))` if valid, `None` otherwise.
    pub(super) fn parse_chord_assignment(line: &str) -> Option<(String, String)> {
        // Must contain '=' to be an assignment
        if !line.contains('=') {
            return None;
        }

        let parts: Vec<&str> = line.split('=').map(|s| s.trim()).collect();
        if parts.len() != 2 || parts[0].is_empty() || parts[1].is_empty() {
            return None;
        }

        let basic = parts[0];
        let full = parts[1];

        // Validate both look like chord symbols (start with A-G, optionally with accidental)
        let first_char = basic.chars().next()?;
        if !first_char.is_ascii_uppercase() || !('A'..='G').contains(&first_char) {
            return None;
        }

        let full_first_char = full.chars().next()?;
        if !full_first_char.is_ascii_uppercase() || !('A'..='G').contains(&full_first_char) {
            return None;
        }

        // Make sure this isn't a directive line (those start with a backslash)
        if basic.starts_with('\\') {
            return None;
        }

        Some((basic.to_string(), full.to_string()))
    }

    /// Check if a line is a pure metadata line (only time sig, key, and/or tempo - no title text)
    /// Examples: "4/4 #G", "120bpm 4/4", "#C", "4/4 treble" (but not "Bass", a name)
    pub(super) fn looks_like_pure_metadata_line(line: &str) -> bool {
        let parts: Vec<&str> = line.split_whitespace().filter(|word| Self::clef_keyword(word).is_none()).collect();
        if parts.is_empty() {
            return false;
        }

        // All parts must be recognized as metadata tokens
        for part in &parts {
            // A bare number 1-7 is a Nashville scale degree (a chord), not a
            // tempo — real tempos are larger. Without this, `1 4 6 5` reads as a
            // pure-metadata line and is consumed before the chord check, so the
            // chart renders nothing.
            let is_tempo = Tempo::parse_text(part).is_some() && !part.parse::<u32>().is_ok_and(|n| (1..=7).contains(&n));
            // `24/7` is a name: no meter counts sevenths.
            let is_time_sig = Self::parse_time_signature(part).is_some_and(|(_, value)| value.is_power_of_two());
            let is_key = (part.starts_with('#') || part.starts_with('b')) && Key::parse(part).is_ok();

            if !is_tempo && !is_time_sig && !is_key {
                return false;
            }
        }

        true
    }

    /// Check if a line looks like chord content (starts with chord symbols or scale degrees)
    /// Examples: "C Am G D", "1 4 5 1", "Cmaj7/// Dm7///"
    pub(super) fn looks_like_chord_content(line: &str) -> bool {
        // A line that opens with a barline is bars, never a subtitle.
        if line.trim_start().starts_with('|') {
            return true;
        }
        let first_token = line.split_whitespace().next().unwrap_or("");
        // `A Thousand Years`, `Amazing Grace`, `5 Years Time`: a title opens
        // as a chord does, and a word in it says which it is.
        if first_token.is_empty() || has_a_word(line) {
            return false;
        }

        // Check for scale degree (1-7 optionally followed by modifiers)
        // But NOT time signatures like "4/4" or "6/8"
        if let Some(first_char) = first_token.chars().next()
            && first_char.is_ascii_digit()
            && ('1'..='7').contains(&first_char)
        {
            // Make sure it's not a time signature (digit/digit pattern)
            if Self::parse_time_signature(first_token).is_some() {
                return false;
            }
            return true;
        }

        // Check for chord symbol pattern: starts with A-G, optionally with # or b
        let chord_start = first_token.chars().next().unwrap_or(' ');
        if matches!(chord_start, 'A'..='G') {
            // Could be a chord like "C", "Am", "Cmaj7"
            // But also could be a word in a title - check if it has chord-like modifiers
            let rest = &first_token[1..];
            // Common chord modifiers: m, maj, min, 7, 9, sus, dim, aug, +, #, b, /
            if rest.is_empty()
                || rest.starts_with('m')
                || rest.starts_with("maj")
                || rest.starts_with("min")
                || rest.starts_with("dim")
                || rest.starts_with("aug")
                || rest.starts_with('+')
                || rest.starts_with("sus")
                || rest.starts_with('7')
                || rest.starts_with('9')
                || rest.starts_with("11")
                || rest.starts_with("13")
                || rest.starts_with('#')
                || rest.starts_with('b')
                || rest.starts_with('/')
                || rest.starts_with('_')
            {
                return true;
            }
        }

        // Roman numerals are the one chord shape that collides with English.
        // The other two systems can decide on the first token alone — no title
        // opens with a digit, and `Am`/`Cmaj7` carry a modifier no word does —
        // but `I` begins a valid chord line AND "I Will Always Love You". So a
        // numeral line only claims the line when EVERY token on it is a
        // numeral chord; one English word and it is a title again.
        //
        // Without this a chart written in numerals had to open with a section
        // marker to be read at all: `I ii iii IV` on its own became the title,
        // and the chart engraved with no chords in it.
        looks_like_roman_numeral_line(line)
    }

    /// Continue parsing metadata after a pure metadata line was found
    fn continue_metadata_parsing(&mut self, lines: &[&str], start_idx: usize) -> Result<usize, String> {
        let mut idx = start_idx;

        // Skip empty lines and parse settings
        while idx < lines.len() {
            if lines[idx].is_empty() {
                idx += 1;
                continue;
            }

            // Check for settings (lines starting with /)
            if lines[idx].starts_with('\\') {
                self.parse_setting(lines[idx])?;
                idx += 1;
                continue;
            }

            break;
        }

        Ok(idx)
    }
}

// endregion: --- Metadata Parsing

/// Whether a line has a word in it: letters alone that are no chord
/// (`Grace`, `Years`), outside its cues (`"big hit"`), its melodies
/// (`m{ … }`) and its commands (`\fermata`, `@keys`).
fn has_a_word(line: &str) -> bool {
    let mut closes = None;
    let bare: String = line
        .chars()
        .filter(|&c| {
            let hidden = closes.is_some();
            match closes {
                Some(end) if c == end => closes = None,
                None if c == '"' => closes = Some('"'),
                None if c == '{' => closes = Some('}'),
                _ => {}
            }
            !hidden && closes.is_none()
        })
        .collect();
    bare.split_whitespace()
        .filter(|token| !token.starts_with(['\\', '@', '$', '<', '[']))
        .map(|token| token.trim_matches(|c: char| matches!(c, ',' | '.' | '!' | '?' | '(' | ')' | '\'' | '>' | ':' | ';')))
        .any(|token| {
            token.chars().count() > 1
                && token.chars().all(|c| c.is_alphabetic() || matches!(c, '\'' | '\u{2019}'))
                && !is_letters_of_a_chord(token)
                && !is_roman_numeral_chord(token)
                && token != "pickup"
        })
}

/// Whether letters alone spell a chord: a root, then only a quality's
/// names (`Bbm`, `Gsus`, `dmaj`).
fn is_letters_of_a_chord(token: &str) -> bool {
    let mut rest = token;
    if !rest.starts_with(|c: char| matches!(c.to_ascii_uppercase(), 'A'..='G')) {
        return false;
    }
    rest = &rest[1..];
    rest = rest.strip_prefix('b').unwrap_or(rest);
    while let Some(after) = ["maj", "Maj", "min", "dim", "aug", "sus", "add", "alt", "omit", "no", "m", "M"]
        .iter()
        .find_map(|part| rest.strip_prefix(part))
    {
        rest = after;
    }
    rest.is_empty()
}

/// Every token on the line is a Roman-numeral chord. Strict on purpose — see
/// `looks_like_chord_content`, which is the only reason it has to be.
pub(super) fn looks_like_roman_numeral_line(line: &str) -> bool {
    let mut saw_chord = false;
    for token in line.split_whitespace() {
        // Bar lines are punctuation between chords, not chords.
        if token.chars().all(|c| c == '|') {
            continue;
        }
        if !is_roman_numeral_chord(token) {
            return false;
        }
        saw_chord = true;
    }
    saw_chord
}
/// A single token that reads as a Roman-numeral chord: an optional accidental,
/// a degree in 1–7 spelled in one consistent case, then whatever quality or
/// extension the chord parser will make of the rest.
pub(super) fn is_roman_numeral_chord(token: &str) -> bool {
    let chars: Vec<char> = token.chars().collect();
    let mut i = 0;
    if matches!(chars.first(), Some('#' | 'b' | '\u{266f}' | '\u{266d}'))
        && chars.get(1).is_some_and(|c| matches!(c.to_ascii_uppercase(), 'I' | 'V'))
    {
        i = 1;
    }
    let start = i;
    let Some(upper) = chars.get(i).map(char::is_ascii_uppercase) else {
        return false;
    };
    while chars
        .get(i)
        .is_some_and(|c| matches!(c.to_ascii_uppercase(), 'I' | 'V') && c.is_ascii_uppercase() == upper)
    {
        i += 1;
    }
    let numeral: String = chars[start..i].iter().collect();
    matches!(
        numeral.to_ascii_uppercase().as_str(),
        "I" | "II" | "III" | "IV" | "V" | "VI" | "VII"
    )
}
