//! Chart Settings
//!
//! Configuration options for chart parsing and display

use crate::chord::fretboard::{Fretted, Shape};
use crate::chord::{LilySyntax, PushPullBase};
use facet::Facet;
use std::collections::HashMap;

/// Chart configuration settings
#[derive(Debug, Clone, PartialEq, Facet)]
pub struct ChartSettings {
    /// Internal settings storage
    settings: HashMap<ChartSetting, SettingValue>,
    /// Default push/pull base (standard, triplet, or tuplet)
    pub push_mode: PushPullBase,
    /// Swing ratio for MIDI playback (0.5 = straight, 0.6667 = triplet)
    pub swing: Option<f64>,
    /// Seconds into the chart's recording where bar 1 starts
    /// (`\downbeat = 1.25`). With it, an engraving can carry each bar's
    /// time, so a page playing the recording can follow the chart.
    pub downbeat: Option<f64>,
    /// The recording the chart's times belong to (`\media = "song.mp3"`),
    /// as a path or URL relative to where the chart is shown.
    pub media: Option<String>,
}

/// Available chart settings
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Facet)]
#[repr(u8)]
pub enum ChartSetting {
    /// Automatically group repeated phrases into 4-bar units with repeat signs
    SmartRepeats,
    /// Default push/pull mode (standard, triplet, or tuplet number)
    PushMode,
    /// Automatically fill whole/half notes with quarter note slashes
    /// When enabled (default), a whole note chord becomes 4 quarter slashes,
    /// a half note becomes 2 quarter slashes. This is standard for master rhythm charts.
    AutoRhythmSlashes,
    /// Whether push/pull notation alters the rhythm display
    /// When enabled (default), pushed chords create triplet/syncopated notation.
    /// When disabled, pushed chords show apostrophe markers on chord symbols instead.
    PushAltersRhythm,
    /// Swing ratio for MIDI playback (0.5 = straight, 0.6667 = triplet swing)
    Swing,
    /// Chord memory: a bare root recalls the quality its degree last had
    /// (`4` after `4maj7` is `4maj7`). OFF by default — a chord is what is
    /// written; `\chord_memory = true` turns it on for a chart.
    ChordMemory,
    /// When a chord symbol that repeats the one before it is printed. See
    /// [`RepeatChordSymbols`]: `changes` (default), `clusters`, `always`.
    RepeatChordSymbols,
    /// Whether a `%` bar is drawn as the repeat-bar sign, or as the chords
    /// it plays. Not set: as the page it is drawn on does.
    RepeatBarSigns,
    /// How big a printed page's staff and symbols are, as a percentage of
    /// the usual ([`ChartSettings::staff_size`]).
    StaffSize,
    /// The most bars a line of a printed page holds.
    BarsPerLine,
    /// The paper a chart is printed on: `a4` or `letter`.
    Paper,
    /// What stands at the foot of every printed page; blank for nothing.
    Footer,
    /// Whether a key or meter that changes on the next line is also printed
    /// at the end of this one ([`ChartSettings::courtesy_signs`]).
    CourtesySigns,
    /// Whose fretboard diagrams stand under the title: `guitar` or `ukulele`.
    Fretboards,
    /// Shapes of the chart's own, in place of those found
    /// ([`ChartSettings::frets`]).
    Frets,
}

/// The sizes of staff a chart can ask for, percent of the usual.
pub const STAFF_SIZES: std::ops::RangeInclusive<i32> = 50..=200;

/// The bars a line a chart can ask for.
pub const BARS_A_LINE: std::ops::RangeInclusive<i32> = 1..=16;

/// The papers a chart can be printed on.
pub const PAPERS: [&str; 2] = ["a4", "letter"];

/// The shapes in `written` (`C x32010, G 320033`); None for one that isn't.
fn own_shapes(written: &str) -> impl Iterator<Item = Option<(String, Shape)>> + '_ {
    written.split(',').map(str::trim).filter(|one| !one.is_empty()).map(|one| {
        let (chord, shape) = one.split_once(char::is_whitespace)?;
        Some((chord.to_owned(), Shape::parse(shape)?))
    })
}

/// One writable directive, described once so everything downstream can read
/// it from here instead of keeping its own copy.
///
/// The palette in the web editor builds its command list from
/// [`DIRECTIVES`], so a setting added below turns up in the menu with no
/// second edit — the drift this removes is a real one: the parser rejects
/// an unknown `/setting` outright, so a menu that offered one the parser
/// had dropped would hand the user a line that breaks their chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirectiveSpec {
    /// The directive keyword, without its leading slash.
    pub key: &'static str,
    /// What to call it in a menu.
    pub label: &'static str,
    /// A complete, working line — what a menu should insert.
    pub example: &'static str,
    /// One line on what it does.
    pub summary: &'static str,
}

/// Every directive a chart may carry, in the order a menu should show them.
///
/// Includes the ones that are not [`ChartSetting`]s: `\duration`,
/// `\progression`, `\title` and `\subtitle`, which the text parser reads
/// before settings get a look, `\downbeat` and `\media`, which are plain
/// fields of [`ChartSettings`], and `\alias`, which is a naming form rather
/// than a setting.
pub const DIRECTIVES: &[DirectiveSpec] = &[
    DirectiveSpec {
        key: "duration",
        label: "Default duration",
        example: "\\duration 4",
        summary: "the length every chord takes unless it says otherwise",
    },
    DirectiveSpec {
        key: "progression",
        label: "Default progression",
        example: "\\progression G B C Cm",
        summary: "the chords a section falls back to when it names none",
    },
    DirectiveSpec {
        key: "title",
        label: "Title",
        example: "\\title \"Joy To The World (Unspeakable Joy)\"",
        summary: "the title exactly as written, parentheses and all",
    },
    DirectiveSpec {
        key: "subtitle",
        label: "Subtitle",
        example: "\\subtitle \"Live at the Ryman\"",
        summary: "the line under the title",
    },
    DirectiveSpec {
        key: "push",
        label: "Push feel",
        example: "\\push standard",
        summary: "how a pushed chord divides the beat",
    },
    DirectiveSpec {
        key: "swing",
        label: "Swing",
        example: "\\swing straight",
        summary: "straight, triplet, or a ratio",
    },
    DirectiveSpec {
        key: "smart_repeats",
        label: "Smart repeats",
        example: "\\smart_repeats = true",
        summary: "group repeated phrases under repeat signs",
    },
    DirectiveSpec {
        key: "auto_rhythm_slashes",
        label: "Auto rhythm slashes",
        example: "\\auto_rhythm_slashes = true",
        summary: "fill long chords with quarter-note slashes",
    },
    DirectiveSpec {
        key: "push_alters_rhythm",
        label: "Push alters rhythm",
        example: "\\push_alters_rhythm = true",
        summary: "a push changes the notation, not just the symbol",
    },
    DirectiveSpec {
        key: "chord_memory",
        label: "Chord memory",
        example: "\\chord_memory = true",
        summary: "a bare root recalls the quality its degree last had",
    },
    DirectiveSpec {
        key: "repeat_chord_symbols",
        label: "Repeat chord symbols",
        example: "\\repeat_chord_symbols = clusters",
        summary: "changes (default), clusters, or always: when a still-sounding chord is named again",
    },
    DirectiveSpec {
        key: "repeat_bar_signs",
        label: "Repeat-bar signs",
        example: "\\repeat_bar_signs = false",
        summary: "a % bar is drawn as the repeat-bar sign, or (false) as the chords it plays",
    },
    DirectiveSpec {
        key: "staff_size",
        label: "Staff size",
        example: "\\staff_size = 110",
        summary: "how big the staff and its symbols are on a printed page, in percent (50 to 200)",
    },
    DirectiveSpec {
        key: "bars_per_line",
        label: "Bars a line",
        example: "\\bars_per_line = 4",
        summary: "the most bars a line of a printed page holds (1 to 16)",
    },
    DirectiveSpec {
        key: "paper",
        label: "Paper",
        example: "\\paper = letter",
        summary: "the paper it is printed on: a4 or letter",
    },
    DirectiveSpec {
        key: "footer",
        label: "Footer",
        example: "\\footer = \"Second set\"",
        summary: "what stands at the foot of every printed page (\"\" for nothing)",
    },
    DirectiveSpec {
        key: "courtesy_signs",
        label: "Courtesy signs",
        example: "\\courtesy_signs = false",
        summary: "a key or meter that changes on the next line, also printed at the end of this one (on unless false)",
    },
    DirectiveSpec {
        key: "fretboards",
        label: "Fretboard diagrams",
        example: "\\fretboards = guitar",
        summary: "how each chord is held, under the title: guitar or ukulele",
    },
    DirectiveSpec {
        key: "frets",
        label: "Own chord shapes",
        example: "\\frets = \"C x32010, G 320033\"",
        summary: "how you hold a chord, a fret for each string, in place of the shape found",
    },
    DirectiveSpec {
        key: "downbeat",
        label: "Downbeat",
        example: "\\downbeat = 1.25",
        summary: "seconds into the recording where bar 1 starts; a page playing it follows the chart",
    },
    DirectiveSpec {
        key: "media",
        label: "Recording",
        example: "\\media = \"song.mp3\"",
        summary: "the recording the chart's bar times belong to",
    },
    DirectiveSpec {
        key: "alias",
        label: "Alias",
        example: "\\alias name value",
        summary: "give a name to a run of chart text",
    },
];

impl ChartSetting {
    /// The directive that writes this setting.
    ///
    /// Exhaustive on purpose: adding a variant to [`ChartSetting`] fails to
    /// compile until it is described here, which is what keeps [`DIRECTIVES`]
    /// — and so the editor's command menu — from falling behind the parser.
    #[must_use]
    pub const fn directive_key(self) -> &'static str {
        match self {
            Self::SmartRepeats => "smart_repeats",
            Self::PushMode => "push",
            Self::AutoRhythmSlashes => "auto_rhythm_slashes",
            Self::PushAltersRhythm => "push_alters_rhythm",
            Self::Swing => "swing",
            Self::ChordMemory => "chord_memory",
            Self::RepeatChordSymbols => "repeat_chord_symbols",
            Self::RepeatBarSigns => "repeat_bar_signs",
            Self::StaffSize => "staff_size",
            Self::BarsPerLine => "bars_per_line",
            Self::Paper => "paper",
            Self::Footer => "footer",
            Self::CourtesySigns => "courtesy_signs",
            Self::Fretboards => "fretboards",
            Self::Frets => "frets",
        }
    }

    /// Every setting, for tests and for anything enumerating them.
    pub const ALL: &'static [Self] = &[
        Self::SmartRepeats,
        Self::PushMode,
        Self::AutoRhythmSlashes,
        Self::PushAltersRhythm,
        Self::Swing,
        Self::ChordMemory,
        Self::RepeatChordSymbols,
        Self::RepeatBarSigns,
        Self::StaffSize,
        Self::BarsPerLine,
        Self::Paper,
        Self::Footer,
        Self::CourtesySigns,
        Self::Fretboards,
        Self::Frets,
    ];
}

/// Setting value types
#[derive(Debug, Clone, PartialEq, Facet)]
#[repr(u8)]
pub enum SettingValue {
    Bool(bool),
    String(String),
    Number(i32),
}

/// When a chord symbol that repeats the chord already sounding is printed
/// (`\repeat_chord_symbols = …`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RepeatChordSymbols {
    /// A chord still sounding is never named again: a symbol prints when the
    /// harmony changes, and at the start of a line or section.
    #[default]
    Changes,
    /// As `Changes`, but a bar of changes also names its beat-1 chord when
    /// the bar before held that one chord (`Bmaj7` then
    /// `Bmaj7 / G#m7 / C#m9 / F#7 /` names both Bmaj7s).
    Clusters,
    /// Every chord prints its symbol.
    Always,
}

impl RepeatChordSymbols {
    /// Read a directive value. `auto` is the old name of `changes`; a
    /// boolean reads as `always` / `changes`.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_lowercase().as_str() {
            "changes" | "auto" | "false" | "no" | "off" | "0" => Some(Self::Changes),
            "clusters" | "cluster" => Some(Self::Clusters),
            "always" | "true" | "yes" | "on" | "1" => Some(Self::Always),
            _ => None,
        }
    }

    /// The directive value that reads back as this mode.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Changes => "changes",
            Self::Clusters => "clusters",
            Self::Always => "always",
        }
    }
}

impl ChartSettings {
    /// Create new default settings
    pub fn new() -> Self {
        let mut settings = HashMap::new();

        // Set defaults
        settings.insert(ChartSetting::SmartRepeats, SettingValue::Bool(false));
        settings.insert(ChartSetting::AutoRhythmSlashes, SettingValue::Bool(true)); // ON by default
        settings.insert(ChartSetting::PushAltersRhythm, SettingValue::Bool(true)); // ON by default
        settings.insert(ChartSetting::ChordMemory, SettingValue::Bool(false));

        Self {
            settings,
            push_mode: PushPullBase::Standard,
            swing: None,
            downbeat: None,
            media: None,
        }
    }

    /// Parse a directive line (e.g. `\SMART_REPEATS=true` or `\push 4`).
    ///
    /// Supports two syntaxes:
    /// - `/SETTING=value` - standard key=value format
    /// - `\push 4` - space-separated format for push mode specifically
    pub fn parse_setting_line(&mut self, line: &str) -> Result<(), String> {
        // Remove the leading backslash and trim.
        let line = line.trim().trim_start_matches('\\').trim();

        // Try splitting by '=' first (standard format), one after the name:
        // the `=` of `\media "watch?v=b"` is its link's.
        let named = |at: &usize| !line[..*at].trim().contains(char::is_whitespace);
        let (key, value): (String, String) = if let Some(eq_pos) = line.find('=').filter(named) {
            let (k, v) = line.split_at(eq_pos);
            (k.trim().to_uppercase(), v[1..].trim().to_string())
        } else {
            // No '=' found - try space-separated format for PUSH/SWING
            let parts: Vec<&str> = line.split_whitespace().collect();
            let upper = parts.first().map(|s| s.to_uppercase());
            if parts.len() >= 2 && matches!(upper.as_deref(), Some("PUSH") | Some("SWING") | Some("DOWNBEAT") | Some("MEDIA")) {
                (upper.unwrap(), parts[1..].join(" "))
            } else {
                return Err(format!(
                    "Invalid setting format: '{}'. Expected \\SETTING=value or \\push <mode>",
                    line
                ));
            }
        };

        let value = value.as_str();

        match key.as_str() {
            "SMART_REPEATS" => {
                let bool_value = Self::parse_bool(value)?;
                self.set(ChartSetting::SmartRepeats, SettingValue::Bool(bool_value));
                Ok(())
            }
            "PUSH" => {
                self.push_mode = Self::parse_push_mode(value)?;
                Ok(())
            }
            "AUTO_RHYTHM_SLASHES" | "AUTORHYTHMSLASHES" | "AUTO_SLASHES" => {
                let bool_value = Self::parse_bool(value)?;
                self.set(ChartSetting::AutoRhythmSlashes, SettingValue::Bool(bool_value));
                Ok(())
            }
            "CHORD_MEMORY" | "CHORD-MEMORY" | "CHORDMEMORY" => {
                let bool_value = Self::parse_bool(value)?;
                self.set(ChartSetting::ChordMemory, SettingValue::Bool(bool_value));
                Ok(())
            }
            "PUSH_ALTERS_RHYTHM" | "PUSHALTERSRHYTHM" => {
                let bool_value = Self::parse_bool(value)?;
                self.set(ChartSetting::PushAltersRhythm, SettingValue::Bool(bool_value));
                Ok(())
            }
            "REPEAT_CHORD_SYMBOLS" | "REPEATCHORDSYMBOLS" => {
                let mode = RepeatChordSymbols::parse(value)
                    .ok_or_else(|| format!("Invalid repeat_chord_symbols value: '{value}'. Expected 'changes', 'clusters' or 'always'"))?;
                self.set(ChartSetting::RepeatChordSymbols, SettingValue::String(mode.as_str().to_string()));
                Ok(())
            }
            "REPEAT_BAR_SIGNS" | "REPEATBARSIGNS" => {
                let bool_value = Self::parse_bool(value)?;
                self.set(ChartSetting::RepeatBarSigns, SettingValue::Bool(bool_value));
                Ok(())
            }
            "STAFF_SIZE" => {
                let percent = Self::parse_from(value.trim_end_matches('%'), STAFF_SIZES, "staff_size")?;
                self.set(ChartSetting::StaffSize, SettingValue::Number(percent));
                Ok(())
            }
            "BARS_PER_LINE" => {
                let bars = Self::parse_from(value, BARS_A_LINE, "bars_per_line")?;
                self.set(ChartSetting::BarsPerLine, SettingValue::Number(bars));
                Ok(())
            }
            "PAPER" => {
                let paper = value.to_lowercase();
                if !PAPERS.contains(&paper.as_str()) {
                    return Err(format!("Invalid paper: '{value}'. Expected 'a4' or 'letter'"));
                }
                self.set(ChartSetting::Paper, SettingValue::String(paper));
                Ok(())
            }
            "COURTESY_SIGNS" => {
                let signs = Self::parse_bool(value)?;
                self.set(ChartSetting::CourtesySigns, SettingValue::Bool(signs));
                Ok(())
            }
            "FRETBOARDS" => {
                if Fretted::parse(value).is_none() {
                    return Err(format!("Invalid fretboards: '{value}'. Expected 'guitar' or 'ukulele'"));
                }
                self.set(ChartSetting::Fretboards, SettingValue::String(value.trim().to_lowercase()));
                Ok(())
            }
            "FRETS" => {
                let written = value.trim_matches('"').trim();
                if own_shapes(written).any(|shape| shape.is_none()) {
                    return Err(format!(
                        "Invalid frets: '{written}'. Expected a chord and its shape: C x32010, G 320033"
                    ));
                }
                self.set(ChartSetting::Frets, SettingValue::String(written.to_owned()));
                Ok(())
            }
            "FOOTER" => {
                let words = value.trim_matches('"').trim();
                self.set(ChartSetting::Footer, SettingValue::String(words.to_owned()));
                Ok(())
            }
            "DOWNBEAT" => {
                let seconds = value
                    .parse::<f64>()
                    .ok()
                    .filter(|s| s.is_finite())
                    .ok_or_else(|| format!("Invalid downbeat: '{value}'. Expected seconds, e.g. 1.25"))?;
                self.downbeat = Some(seconds);
                Ok(())
            }
            "MEDIA" => {
                let media = value.trim().trim_matches('"').trim();
                if media.is_empty() {
                    return Err("Invalid media: expected a file name, e.g. \"song.mp3\"".into());
                }
                self.media = Some(media.to_string());
                Ok(())
            }
            "SWING" => {
                let swing_value = match value.to_lowercase().as_str() {
                    "triplet" => 0.6667,
                    "straight" | "none" => 0.5,
                    _ => value
                        .parse::<f64>()
                        .map_err(|_| format!("Invalid swing value: '{}'. Expected 'triplet', 'straight', or a number", value))?,
                };
                self.swing = Some(swing_value);
                Ok(())
            }
            _ => Err(format!("Unknown setting: '{}'", key)),
        }
    }

    /// Parse push mode value: "standard", "triplet", a tuplet number, or duration syntax
    ///
    /// Duration syntax examples:
    /// - "4" → quarter note push
    /// - "8" → eighth note push
    /// - "8t" → triplet eighth push
    /// - "4." → dotted quarter push
    /// - "16" → sixteenth note push
    fn parse_push_mode(value: &str) -> Result<PushPullBase, String> {
        let value_lower = value.to_lowercase();
        match value_lower.as_str() {
            "standard" | "normal" | "binary" => Ok(PushPullBase::Standard),
            "triplet" => Ok(PushPullBase::Triplet),
            _ => {
                // Check for duration syntax: number followed by optional 't' (triplet) or '.' (dotted)
                let trimmed = value.trim();
                let (num_part, suffix) = if let Some(stripped) = trimmed.strip_suffix('t') {
                    (stripped, Some('t'))
                } else if let Some(stripped) = trimmed.strip_suffix('.') {
                    (stripped, Some('.'))
                } else {
                    (trimmed, None)
                };

                // Try to parse as a LilySyntax duration first (1, 2, 4, 8, 16, 32)
                if let Some(duration) = LilySyntax::from_number(num_part) {
                    let dotted = suffix == Some('.');
                    let triplet = suffix == Some('t');
                    return Ok(PushPullBase::Duration { duration, dotted, triplet });
                }

                // Try to parse as a tuplet number (3, 5, 7, 9, etc.)
                // Only if there's no suffix (otherwise it would have matched duration)
                if suffix.is_none()
                    && let Ok(n) = num_part.parse::<u8>()
                {
                    if n == 3 {
                        return Ok(PushPullBase::Triplet);
                    }
                    if n >= 4 {
                        // Numbers >= 4 that aren't valid LilySyntax (handled above) are tuplets
                        return Ok(PushPullBase::Tuplet(n));
                    }
                }

                Err(format!(
                    "Invalid push mode: '{}'. Expected 'standard', 'triplet', duration (4, 8t, 16.), or tuplet number",
                    value
                ))
            }
        }
    }

    /// A whole number in `range`, for the setting `name`.
    fn parse_from(value: &str, range: std::ops::RangeInclusive<i32>, name: &str) -> Result<i32, String> {
        value
            .trim()
            .parse()
            .ok()
            .filter(|n| range.contains(n))
            .ok_or_else(|| format!("Invalid {name}: '{value}'. Expected {} to {}", range.start(), range.end()))
    }

    /// Parse a boolean value from string
    fn parse_bool(value: &str) -> Result<bool, String> {
        match value.to_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Ok(true),
            "false" | "0" | "no" | "off" => Ok(false),
            _ => Err(format!("Invalid boolean value: '{}'. Expected true/false", value)),
        }
    }

    /// Set a setting value
    pub fn set(&mut self, setting: ChartSetting, value: SettingValue) {
        self.settings.insert(setting, value);
    }

    /// Get a setting value
    pub fn get(&self, setting: ChartSetting) -> Option<&SettingValue> {
        self.settings.get(&setting)
    }

    /// Get a boolean setting (with default fallback)
    pub fn get_bool(&self, setting: ChartSetting) -> bool {
        match self.settings.get(&setting) {
            Some(SettingValue::Bool(b)) => *b,
            _ => false,
        }
    }

    /// Get a string setting (with default fallback)
    pub fn get_string(&self, setting: ChartSetting) -> Option<String> {
        match self.settings.get(&setting) {
            Some(SettingValue::String(s)) => Some(s.clone()),
            _ => None,
        }
    }

    /// Get a number setting (with default fallback)
    pub fn get_number(&self, setting: ChartSetting) -> Option<i32> {
        match self.settings.get(&setting) {
            Some(SettingValue::Number(n)) => Some(*n),
            _ => None,
        }
    }

    /// Check if smart repeats is enabled
    pub fn smart_repeats(&self) -> bool {
        self.get_bool(ChartSetting::SmartRepeats)
    }

    /// Whether chord memory is on (default: off). See [`ChartSetting::ChordMemory`].
    pub fn chord_memory(&self) -> bool {
        self.get_bool(ChartSetting::ChordMemory)
    }

    /// Whether the chart asks for its `%` bars as the repeat-bar sign, or as
    /// the chords they play (`\repeat_bar_signs = …`). None: as the page it
    /// is drawn on does.
    #[must_use]
    pub fn repeat_bar_signs(&self) -> Option<bool> {
        match self.settings.get(&ChartSetting::RepeatBarSigns) {
            Some(SettingValue::Bool(signs)) => Some(*signs),
            _ => None,
        }
    }

    /// How big a printed page's staff is, 1.0 the usual (`\staff_size = 110`).
    #[must_use]
    pub fn staff_size(&self) -> Option<f64> {
        self.get_number(ChartSetting::StaffSize).map(|percent| f64::from(percent) / 100.0)
    }

    /// The most bars a line of a printed page holds (`\bars_per_line = 4`).
    #[must_use]
    pub fn bars_per_line(&self) -> Option<usize> {
        self.get_number(ChartSetting::BarsPerLine)
            .and_then(|bars| usize::try_from(bars).ok())
    }

    /// The paper it is printed on, one of [`PAPERS`] (`\paper = letter`).
    #[must_use]
    pub fn paper(&self) -> Option<String> {
        self.get_string(ChartSetting::Paper)
    }

    /// What stands at the foot of a printed page (`\footer = "Second set"`),
    /// blank for nothing. None: the page's own.
    #[must_use]
    pub fn footer(&self) -> Option<String> {
        self.get_string(ChartSetting::Footer)
    }

    /// Whether a key or meter that changes on the next line is also printed
    /// at the end of this one: yes, unless `\courtesy_signs = false`.
    #[must_use]
    pub fn courtesy_signs(&self) -> bool {
        !matches!(self.settings.get(&ChartSetting::CourtesySigns), Some(SettingValue::Bool(false)))
    }

    /// The instrument whose fretboard diagrams it shows
    /// (`\fretboards = guitar`).
    #[must_use]
    pub fn fretboards(&self) -> Option<Fretted> {
        self.get_string(ChartSetting::Fretboards).and_then(|name| Fretted::parse(&name))
    }

    /// The chart's own shapes, each by the chord symbol it is for
    /// (`\frets = "C x32010, G 320033"`).
    #[must_use]
    pub fn frets(&self) -> Vec<(String, Shape)> {
        let written = self.get_string(ChartSetting::Frets).unwrap_or_default();
        own_shapes(&written).flatten().collect()
    }

    /// Whether it is played with a swing (`\swing triplet`).
    #[must_use]
    pub fn swings(&self) -> bool {
        self.swing.is_some_and(|share| share > 0.5)
    }

    /// When a still-sounding chord's symbol is printed again
    /// (`\repeat_chord_symbols = …`). Default [`RepeatChordSymbols::Changes`].
    pub fn repeat_chord_symbols(&self) -> RepeatChordSymbols {
        self.get_string(ChartSetting::RepeatChordSymbols)
            .and_then(|s| RepeatChordSymbols::parse(&s))
            .unwrap_or_default()
    }

    /// Whether every chord prints its symbol, repeats included
    /// (`\repeat_chord_symbols = always`).
    pub fn repeat_chord_symbols_always(&self) -> bool {
        self.repeat_chord_symbols() == RepeatChordSymbols::Always
    }

    /// Check if auto rhythm slashes is enabled (default: true)
    ///
    /// When enabled, whole notes and half notes in rhythm charts are automatically
    /// expanded to quarter note slashes. For example:
    /// - A whole note chord becomes 4 quarter slashes
    /// - A half note chord becomes 2 quarter slashes
    ///
    /// This is standard notation for master rhythm charts.
    pub fn auto_rhythm_slashes(&self) -> bool {
        // Default to true if not explicitly set
        match self.settings.get(&ChartSetting::AutoRhythmSlashes) {
            Some(SettingValue::Bool(b)) => *b,
            _ => true, // Default ON
        }
    }

    /// Check if push alters rhythm is enabled (default: true)
    ///
    /// When enabled, pushed chords create triplet/syncopated rhythm notation
    /// showing exactly when the chord should be played.
    ///
    /// When disabled, pushed chords show simple apostrophe markers on the
    /// chord symbols (`'C` for push, `C'` for pull) in a contrasting color.
    /// The rhythm notation remains on-beat for simpler reading.
    pub fn push_alters_rhythm(&self) -> bool {
        // Default to true if not explicitly set
        match self.settings.get(&ChartSetting::PushAltersRhythm) {
            Some(SettingValue::Bool(b)) => *b,
            _ => true, // Default ON
        }
    }
}

impl Default for ChartSettings {
    fn default() -> Self {
        Self::new()
    }
}

impl ChartSettings {
    /// Create a checkpoint of the current settings state.
    /// This is used for section-scoped settings - settings declared inside a section
    /// are temporary and reset after the section ends.
    pub fn checkpoint(&self) -> ChartSettingsCheckpoint {
        ChartSettingsCheckpoint {
            settings: self.settings.clone(),
            push_mode: self.push_mode,
            swing: self.swing,
            downbeat: self.downbeat,
            media: self.media.clone(),
        }
    }

    /// Restore settings from a checkpoint.
    /// Any settings changed since the checkpoint was created are reverted.
    pub fn restore(&mut self, checkpoint: ChartSettingsCheckpoint) {
        self.settings = checkpoint.settings;
        self.push_mode = checkpoint.push_mode;
        self.swing = checkpoint.swing;
        self.downbeat = checkpoint.downbeat;
        self.media = checkpoint.media;
    }
}

/// A checkpoint of chart settings state.
/// Used to implement section-scoped settings that reset after the section ends.
#[derive(Debug, Clone)]
pub struct ChartSettingsCheckpoint {
    settings: HashMap<ChartSetting, SettingValue>,
    push_mode: PushPullBase,
    swing: Option<f64>,
    downbeat: Option<f64>,
    media: Option<String>,
}

impl ChartSetting {
    /// Get the display name for this setting
    pub fn name(&self) -> &'static str {
        match self {
            ChartSetting::SmartRepeats => "SMART_REPEATS",
            ChartSetting::PushMode => "PUSH",
            ChartSetting::AutoRhythmSlashes => "AUTO_RHYTHM_SLASHES",
            ChartSetting::PushAltersRhythm => "PUSH_ALTERS_RHYTHM",
            ChartSetting::Swing => "SWING",
            ChartSetting::ChordMemory => "CHORD_MEMORY",
            ChartSetting::RepeatChordSymbols => "REPEAT_CHORD_SYMBOLS",
            ChartSetting::RepeatBarSigns => "REPEAT_BAR_SIGNS",
            ChartSetting::StaffSize => "STAFF_SIZE",
            ChartSetting::BarsPerLine => "BARS_PER_LINE",
            ChartSetting::Paper => "PAPER",
            ChartSetting::Footer => "FOOTER",
            ChartSetting::CourtesySigns => "COURTESY_SIGNS",
            ChartSetting::Fretboards => "FRETBOARDS",
            ChartSetting::Frets => "FRETS",
        }
    }
}

#[cfg(test)]
mod tests {

    /// Every directive in the table is one the parser actually accepts.
    ///
    /// The menu inserts these verbatim, and an unknown `/setting` is a hard
    /// error rather than something ignored — so a stale entry here would
    /// hand someone a line that breaks their chart.
    #[test]
    fn every_directive_example_parses() {
        for spec in DIRECTIVES {
            // `\duration`, `\progression`, `\title`, `\subtitle` and `\alias`
            // are read by the text parser before settings see the line; the
            // rest must round-trip
            // through here.
            if matches!(spec.key, "duration" | "progression" | "alias" | "title" | "subtitle") {
                continue;
            }
            let mut settings = ChartSettings::new();
            assert!(
                settings.parse_setting_line(spec.example).is_ok(),
                "{} offers {:?}, which parse_setting_line rejects",
                spec.label,
                spec.example,
            );
        }
    }

    /// Every setting the parser knows is described in the table.
    ///
    /// `directive_key` is exhaustive, so a new `ChartSetting` variant will
    /// not compile until it is named; this is the other half — it has to
    /// reach the table too, or the menu never offers it.
    #[test]
    fn every_setting_has_a_directive() {
        for setting in ChartSetting::ALL {
            let key = setting.directive_key();
            assert!(
                DIRECTIVES.iter().any(|d| d.key == key),
                "{setting:?} writes \\\\{key}, which no DirectiveSpec describes"
            );
        }
    }

    /// Each example actually starts with the directive it claims to be.
    #[test]
    fn every_example_matches_its_key() {
        for spec in DIRECTIVES {
            assert!(
                spec.example.starts_with(&format!("\\{}", spec.key)),
                "{:?} is not an example of \\{}",
                spec.example,
                spec.key,
            );
        }
    }
    use super::*;

    #[test]
    fn test_default_settings() {
        let settings = ChartSettings::new();
        assert!(!settings.smart_repeats());
    }

    #[test]
    fn chord_memory_is_off_until_a_chart_turns_it_on() {
        let mut settings = ChartSettings::new();
        assert!(!settings.chord_memory());
        settings.parse_setting_line("\\CHORD_MEMORY=true").unwrap();
        assert!(settings.chord_memory());
        settings.parse_setting_line("\\chord-memory = false").unwrap();
        assert!(!settings.chord_memory());
    }

    #[test]
    fn repeat_bar_signs_are_the_pages_choice_until_set() {
        let mut settings = ChartSettings::new();
        assert_eq!(settings.repeat_bar_signs(), None);
        settings.parse_setting_line("\\repeat_bar_signs = false").unwrap();
        assert_eq!(settings.repeat_bar_signs(), Some(false));
        settings.parse_setting_line("\\REPEAT_BAR_SIGNS=true").unwrap();
        assert_eq!(settings.repeat_bar_signs(), Some(true));
    }

    #[test]
    fn fretboards_and_a_chart_s_own_shapes_are_read() {
        let mut settings = ChartSettings::new();
        assert_eq!((settings.fretboards(), settings.frets()), (None, Vec::new()));
        settings.parse_setting_line("\\fretboards = Guitar").unwrap();
        settings.parse_setting_line("\\frets = \"C x32010, G/B x20033\"").unwrap();
        assert_eq!(settings.fretboards(), Some(Fretted::Guitar));
        let own: Vec<String> = settings.frets().into_iter().map(|(chord, _)| chord).collect();
        assert_eq!(own, ["C", "G/B"]);
        for refused in ["\\fretboards = kazoo", "\\frets = \"C\"", "\\frets = \"C x3\""] {
            assert!(settings.parse_setting_line(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn the_printed_page_is_the_usual_one_until_set() {
        let mut settings = ChartSettings::new();
        assert_eq!((settings.staff_size(), settings.bars_per_line()), (None, None));
        assert_eq!((settings.paper(), settings.footer()), (None, None));
        for line in [
            "\\staff_size = 110%",
            "\\bars_per_line = 6",
            "\\paper = Letter",
            "\\footer = \"Second set\"",
        ] {
            settings.parse_setting_line(line).unwrap();
        }
        assert_eq!((settings.staff_size(), settings.bars_per_line()), (Some(1.1), Some(6)));
        assert_eq!(settings.paper().as_deref(), Some("letter"));
        assert_eq!(settings.footer().as_deref(), Some("Second set"));
        settings.parse_setting_line("\\footer = \"\"").unwrap();
        assert_eq!(settings.footer().as_deref(), Some(""));
        for refused in ["\\staff_size = 20", "\\bars_per_line = 0", "\\paper = napkin"] {
            assert!(settings.parse_setting_line(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn repeat_chord_symbols_is_changes_until_set() {
        let mut settings = ChartSettings::new();
        assert_eq!(settings.repeat_chord_symbols(), RepeatChordSymbols::Changes);
        settings.parse_setting_line("\\repeat_chord_symbols = always").unwrap();
        assert!(settings.repeat_chord_symbols_always());
        settings.parse_setting_line("\\repeat_chord_symbols = clusters").unwrap();
        assert_eq!(settings.repeat_chord_symbols(), RepeatChordSymbols::Clusters);
        assert!(!settings.repeat_chord_symbols_always());
        settings.parse_setting_line("\\repeat_chord_symbols = changes").unwrap();
        assert_eq!(settings.repeat_chord_symbols(), RepeatChordSymbols::Changes);
        settings.parse_setting_line("\\repeat_chord_symbols = auto").unwrap();
        assert!(!settings.repeat_chord_symbols_always());
        assert!(settings.parse_setting_line("\\repeat_chord_symbols = sometimes").is_err());
    }

    #[test]
    fn test_parse_smart_repeats_true() {
        let mut settings = ChartSettings::new();
        settings.parse_setting_line("\\SMART_REPEATS=true").unwrap();
        assert!(settings.smart_repeats());
    }

    #[test]
    fn test_parse_smart_repeats_false() {
        let mut settings = ChartSettings::new();
        settings.parse_setting_line("\\SMART_REPEATS=false").unwrap();
        assert!(!settings.smart_repeats());
    }

    #[test]
    fn test_parse_bool_variations() {
        let mut settings = ChartSettings::new();

        // Test various true values
        settings.parse_setting_line("\\SMART_REPEATS=1").unwrap();
        assert!(settings.smart_repeats());

        settings.parse_setting_line("\\SMART_REPEATS=yes").unwrap();
        assert!(settings.smart_repeats());

        settings.parse_setting_line("\\SMART_REPEATS=on").unwrap();
        assert!(settings.smart_repeats());

        // Test various false values
        settings.parse_setting_line("\\SMART_REPEATS=0").unwrap();
        assert!(!settings.smart_repeats());

        settings.parse_setting_line("\\SMART_REPEATS=no").unwrap();
        assert!(!settings.smart_repeats());

        settings.parse_setting_line("\\SMART_REPEATS=off").unwrap();
        assert!(!settings.smart_repeats());
    }

    #[test]
    fn test_parse_invalid_setting() {
        let mut settings = ChartSettings::new();
        let result = settings.parse_setting_line("\\UNKNOWN_SETTING=true");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_invalid_format() {
        let mut settings = ChartSettings::new();
        let result = settings.parse_setting_line("\\SMART_REPEATS");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_invalid_bool() {
        let mut settings = ChartSettings::new();
        let result = settings.parse_setting_line("\\SMART_REPEATS=maybe");
        assert!(result.is_err());
    }

    #[test]
    fn test_case_insensitive_setting_name() {
        let mut settings = ChartSettings::new();
        settings.parse_setting_line("\\smart_repeats=true").unwrap();
        assert!(settings.smart_repeats());
    }

    #[test]
    fn test_whitespace_handling() {
        let mut settings = ChartSettings::new();
        settings.parse_setting_line("  \\  SMART_REPEATS  =  true  ").unwrap();
        assert!(settings.smart_repeats());
    }

    #[test]
    fn test_push_mode_standard() {
        let mut settings = ChartSettings::new();
        settings.parse_setting_line("\\push=standard").unwrap();
        assert!(matches!(settings.push_mode, PushPullBase::Standard));
    }

    #[test]
    fn test_push_mode_triplet() {
        let mut settings = ChartSettings::new();
        settings.parse_setting_line("\\push=triplet").unwrap();
        assert!(matches!(settings.push_mode, PushPullBase::Triplet));
    }

    #[test]
    fn test_push_mode_duration_quarter() {
        let mut settings = ChartSettings::new();
        settings.parse_setting_line("\\push=4").unwrap();
        match settings.push_mode {
            PushPullBase::Duration { duration, dotted, triplet } => {
                assert_eq!(duration, LilySyntax::Quarter);
                assert!(!dotted);
                assert!(!triplet);
            }
            _ => panic!("Expected Duration variant"),
        }
    }

    #[test]
    fn test_push_mode_duration_eighth_triplet() {
        let mut settings = ChartSettings::new();
        settings.parse_setting_line("\\push=8t").unwrap();
        match settings.push_mode {
            PushPullBase::Duration { duration, dotted, triplet } => {
                assert_eq!(duration, LilySyntax::Eighth);
                assert!(!dotted);
                assert!(triplet);
            }
            _ => panic!("Expected Duration variant"),
        }
    }

    #[test]
    fn test_push_mode_duration_dotted() {
        let mut settings = ChartSettings::new();
        settings.parse_setting_line("\\push=4.").unwrap();
        match settings.push_mode {
            PushPullBase::Duration { duration, dotted, triplet } => {
                assert_eq!(duration, LilySyntax::Quarter);
                assert!(dotted);
                assert!(!triplet);
            }
            _ => panic!("Expected Duration variant"),
        }
    }

    #[test]
    fn test_push_mode_sixteenth() {
        let mut settings = ChartSettings::new();
        settings.parse_setting_line("\\push=16").unwrap();
        match settings.push_mode {
            PushPullBase::Duration { duration, dotted, triplet } => {
                assert_eq!(duration, LilySyntax::Sixteenth);
                assert!(!dotted);
                assert!(!triplet);
            }
            _ => panic!("Expected Duration variant"),
        }
    }

    #[test]
    fn test_push_mode_space_separated() {
        // Test that "\push 4" works without equals sign
        let mut settings = ChartSettings::new();
        settings.parse_setting_line("\\push 4").unwrap();
        match settings.push_mode {
            PushPullBase::Duration { duration, dotted, triplet } => {
                assert_eq!(duration, LilySyntax::Quarter);
                assert!(!dotted);
                assert!(!triplet);
            }
            _ => panic!("Expected Duration variant"),
        }

        // Also test with triplet modifier
        settings.parse_setting_line("\\push 8t").unwrap();
        match settings.push_mode {
            PushPullBase::Duration { duration, dotted, triplet } => {
                assert_eq!(duration, LilySyntax::Eighth);
                assert!(!dotted);
                assert!(triplet);
            }
            _ => panic!("Expected Duration variant with triplet"),
        }
    }

    #[test]
    fn test_settings_checkpoint_restore() {
        let mut settings = ChartSettings::new();

        // Set to triplet mode
        settings.parse_setting_line("\\push=triplet").unwrap();
        settings.parse_setting_line("\\smart_repeats=true").unwrap();

        // Create checkpoint
        let checkpoint = settings.checkpoint();

        // Change settings
        settings.parse_setting_line("\\push=standard").unwrap();
        settings.parse_setting_line("\\smart_repeats=false").unwrap();

        // Verify changes took effect
        assert!(matches!(settings.push_mode, PushPullBase::Standard));
        assert!(!settings.smart_repeats());

        // Restore from checkpoint
        settings.restore(checkpoint);

        // Verify restoration
        assert!(matches!(settings.push_mode, PushPullBase::Triplet));
        assert!(settings.smart_repeats());
    }

    #[test]
    fn downbeat_and_media_are_read_in_both_forms() {
        let mut settings = ChartSettings::new();
        settings.parse_setting_line("\\downbeat = 1.25").unwrap();
        settings.parse_setting_line("\\media \"Joy To The World.mp3\"").unwrap();
        assert_eq!(settings.downbeat, Some(1.25));
        assert_eq!(settings.media.as_deref(), Some("Joy To The World.mp3"));
        settings.parse_setting_line("\\downbeat 0").unwrap();
        assert_eq!(settings.downbeat, Some(0.0));
        assert!(settings.parse_setting_line("\\downbeat = soon").is_err());
        assert!(settings.parse_setting_line("\\media = \"\"").is_err());
    }
}
