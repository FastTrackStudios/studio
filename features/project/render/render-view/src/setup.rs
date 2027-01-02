//! The render setup as the window's form holds it ([`Setup`]): what's
//! heard, over what, in what format, brought to what level, and named how;
//! each choice one of a short list, and the request it makes ([`Setup::request`]).

use render::{BounceRequest, BounceSongs, Channels, FileType, Format, Naming, Normalize, Range, RenderRequest, Sample, Source, Version};
use track::TrackId;

/// What's heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Heard {
    /// The whole mix, at the master.
    #[default]
    Master,
    /// The mix, and a file per bus, in one pass.
    MixAndBuses,
    /// A file per track, through its folders and the master.
    Stems,
    /// A file per track, before its folder.
    Alone,
    /// The mix once per version (a language's vocals), without the others'.
    Versions,
}

/// Of which songs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Songs {
    /// The one open.
    #[default]
    This,
    /// Every one of the set being played: the album.
    Set,
}

/// Over what.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Over {
    #[default]
    WholeSong,
    TimeSelection,
    Seconds,
    /// A file per region.
    EachRegion,
}

/// Brought to what level.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Level {
    #[default]
    AsItIs,
    /// Integrated loudness to −14 LUFS, true peak under −1 dBTP (streaming).
    Streaming,
    /// Sample peak to −1 dBFS.
    Peak,
}

/// The form.
#[derive(Debug, Clone, PartialEq)]
pub struct Setup {
    /// Stable identities and labels from the mixer, for this song only.
    pub buses: Vec<(TrackId, String)>,
    /// The versions the selected tracks stand for, of this song only.
    pub versions: Vec<Version>,
    pub songs: Songs,
    pub heard: Heard,
    /// Whether the open song has a mastering section with something in it.
    pub has_mastering: bool,
    /// The mix through its mastering section, not the mix only.
    pub mastering: bool,
    pub over: Over,
    pub start: String,
    pub end: String,
    pub sample: Sample,
    pub rate: u32,
    /// A bounce's rate; none: the project's.
    pub bounce_rate: Option<u32>,
    /// Whether it plays on past the song's end until it has rung out.
    pub tail: bool,
    pub mono: bool,
    pub dither: bool,
    pub aiff: bool,
    pub level: Level,
    /// The name, wildcards and all (`$project`, `$track`, `$region`).
    pub pattern: String,
    /// The folder, counted from the song's or a whole path.
    pub folder: String,
}

impl Default for Setup {
    /// The master, the whole song until it has rung out, 24-bit 48 kHz
    /// stereo WAV as it is, `Renders/<song>.wav`.
    fn default() -> Setup {
        Setup {
            buses: Vec::new(),
            versions: Vec::new(),
            songs: Songs::This,
            heard: Heard::Master,
            has_mastering: false,
            mastering: false,
            over: Over::WholeSong,
            start: "0".into(),
            end: String::new(),
            sample: Sample::Int24,
            rate: 48_000,
            bounce_rate: None,
            tail: true,
            mono: false,
            dither: false,
            aiff: false,
            level: Level::AsItIs,
            pattern: "$project".into(),
            folder: "Renders".into(),
        }
    }
}

/// The choices each list offers, with what the form says for each.
pub const SONGS: [(Songs, &str); 2] = [(Songs::This, "This song"), (Songs::Set, "Every song in the set")];
pub const HEARD: [(Heard, &str); 5] = [
    (Heard::Master, "Master mix"),
    (Heard::MixAndBuses, "Mix and stems (each bus)"),
    (Heard::Stems, "Stems (each track)"),
    (Heard::Alone, "Tracks alone (before their folder)"),
    (Heard::Versions, "A mix per version"),
];
pub const MASTERING: [(bool, &str); 2] = [(false, "Mix only"), (true, "With mastering")];
pub const TAIL: [(bool, &str); 2] = [(true, "Until it has rung out"), (false, "None")];
/// What the form says in place of the bounds for a bounce ([`Setup::bounce`]).
pub const ALWAYS_WHOLE: &str = "Entire song, always (for a part of it, choose the master or the stems)";
pub const OVER: [(Over, &str); 4] = [
    (Over::WholeSong, "Entire song"),
    (Over::TimeSelection, "Time selection"),
    (Over::EachRegion, "Each region"),
    (Over::Seconds, "Start / end"),
];
pub const SAMPLES: [(Sample, &str); 4] = [
    (Sample::Int16, "16-bit PCM"),
    (Sample::Int24, "24-bit PCM"),
    (Sample::Int32, "32-bit PCM"),
    (Sample::Float32, "32-bit float"),
];
pub const LEVELS: [(Level, &str); 3] = [
    (Level::AsItIs, "As it is"),
    (Level::Streaming, "−14 LUFS, −1 dBTP"),
    (Level::Peak, "Peak −1 dBFS"),
];

impl Setup {
    /// This form with a preset's choices: the songs, the buses and the
    /// versions stay the open song's.
    #[must_use]
    pub fn with(&self, preset: &Setup) -> Setup {
        Setup {
            buses: self.buses.clone(),
            versions: self.versions.clone(),
            songs: Songs::This,
            has_mastering: self.has_mastering,
            ..preset.clone()
        }
    }

    /// Whether it asks which of the two the mix is: where a mix is made, of
    /// a song with a mastering section (a set's songs may have one).
    #[must_use]
    pub fn asks_mastering(&self) -> bool {
        (self.has_mastering || self.songs == Songs::Set) && matches!(self.heard, Heard::Master | Heard::MixAndBuses | Heard::Versions)
    }

    /// Whether the mix goes through its mastering section.
    fn mastered(&self) -> bool {
        self.mastering && self.asks_mastering()
    }

    /// Whether the form is complete: bounds typed in need both ends, and a
    /// mix per version needs two to tell apart.
    #[must_use]
    pub fn ready(&self) -> bool {
        let bounce = self.bounce().is_some();
        let bounds = self.over != Over::Seconds || self.span().is_some();
        let versions = self.heard != Heard::Versions || self.versions.len() > 1;
        bounce || (bounds && versions)
    }

    /// The two boxes must give a complete, finite span before Render is enabled.
    pub fn span(&self) -> Option<Range> {
        let from = self.start.parse::<f64>().ok()?;
        let to = self.end.parse::<f64>().ok()?;
        (0.0 <= from && from < to && to.is_finite()).then_some(Range::Span { from, to })
    }

    /// The bounce the form asks for, when it's one: a whole set, or the mix
    /// and its buses together. The bounds, channels, level and names are a
    /// render's: a bounce is each whole song, stereo, as it is, under its
    /// own name. The folder is as the form says it: the host makes one
    /// counted from the song's whole. None: a bounce's own, `Renders`.
    #[must_use]
    pub fn bounce(&self) -> Option<BounceRequest> {
        if self.songs == Songs::This && self.heard != Heard::MixAndBuses {
            return None;
        }
        let asked = BounceRequest::default();
        Some(BounceRequest {
            songs: match self.songs {
                Songs::This => BounceSongs::Open,
                Songs::Set => BounceSongs::PlayingSet,
            },
            stems: self.heard != Heard::Master,
            mastering: self.mastered(),
            buses: if self.songs == Songs::This {
                self.buses.iter().map(|(id, _)| format!("#{}", id.0)).collect()
            } else {
                Vec::new()
            },
            sample: self.sample,
            sample_rate: self.bounce_rate,
            tail_ms: if self.tail { asked.tail_ms } else { 0 },
            folder: Some(self.folder.trim().to_owned()).filter(|folder| !matches!(folder.as_str(), "" | "Renders")),
            ..asked
        })
    }

    /// The request the form makes, `tracks` the tracks when it's a file for
    /// each: its name gets the track's (`$track`) unless the pattern names it,
    /// a region's (`$region`) likewise.
    #[must_use]
    pub fn request(&self, tracks: &[TrackId]) -> RenderRequest {
        let source = match self.heard {
            Heard::Master | Heard::MixAndBuses => Source::Master,
            Heard::Stems => Source::Stems {
                tracks: tracks.iter().copied().collect(),
            },
            Heard::Alone => Source::Alone {
                tracks: tracks.iter().copied().collect(),
            },
            Heard::Versions => Source::Versions {
                versions: self.versions.clone(),
            },
        };
        let range = match self.over {
            Over::WholeSong => Range::WholeSong,
            Over::TimeSelection => Range::TimeSelection,
            Over::Seconds => self.span().unwrap_or(Range::Span { from: 0.0, to: 0.0 }),
            Over::EachRegion => Range::EachRegion,
        };
        let normalize = match self.level {
            Level::AsItIs => Normalize::Off,
            Level::Streaming => Normalize::Loudness {
                lufs: -14.0,
                ceiling: Some(-1.0),
            },
            Level::Peak => Normalize::Peak { dbfs: -1.0 },
        };
        let mut pattern = self.pattern.trim().to_owned();
        if pattern.is_empty() {
            pattern = "$project".into();
        }
        if self.over == Over::EachRegion && !pattern.contains("$region") {
            pattern.push_str(" $region");
        }
        if self.heard == Heard::Versions && !pattern.contains("$track") {
            pattern.push_str(" $track");
        }
        if matches!(self.heard, Heard::Stems | Heard::Alone) && !pattern.contains("$track") {
            pattern.push_str(" $tracknumber $track");
        }
        RenderRequest {
            source,
            mastering: self.mastered(),
            dither: self.dither && self.sample != Sample::Float32,
            range,
            format: Format {
                sample_rate: self.rate,
                sample: self.sample,
                channels: if self.mono { Channels::Mono } else { Channels::Stereo },
                file_type: if self.aiff { FileType::Aiff } else { FileType::Wav },
            },
            normalize,
            naming: Naming {
                folder: if self.folder.trim().is_empty() {
                    "Renders".into()
                } else {
                    self.folder.trim().to_owned()
                },
                pattern,
            },
            ..RenderRequest::default()
        }
    }
}
