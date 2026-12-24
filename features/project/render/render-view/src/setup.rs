//! The render setup as the window's form holds it ([`Setup`]): what's
//! heard, over what, in what format, brought to what level, and named how;
//! each choice one of a short list, and the request it makes ([`Setup::request`]).

use render::{Channels, FileType, Format, Naming, Normalize, Range, RenderRequest, Sample, Source};
use track::TrackId;

/// What's heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Heard {
    /// The whole mix, at the master.
    #[default]
    Master,
    /// A file per track.
    Stems,
}

/// Over what.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Over {
    #[default]
    WholeSong,
    TimeSelection,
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
    pub heard: Heard,
    pub over: Over,
    pub sample: Sample,
    pub rate: u32,
    pub mono: bool,
    pub level: Level,
    /// The name, wildcards and all (`$project`, `$track`, `$region`).
    pub pattern: String,
    /// The folder, beside the song.
    pub folder: String,
}

impl Default for Setup {
    /// The master, the whole song, 24-bit 48 kHz stereo WAV as it is,
    /// `Renders/<song>.wav`.
    fn default() -> Setup {
        Setup {
            heard: Heard::Master,
            over: Over::WholeSong,
            sample: Sample::Int24,
            rate: 48_000,
            mono: false,
            level: Level::AsItIs,
            pattern: "$project".into(),
            folder: "Renders".into(),
        }
    }
}

/// The choices each list offers, with what the form says for each.
pub const HEARD: [(Heard, &str); 2] = [(Heard::Master, "Master mix"), (Heard::Stems, "Stems (each track)")];
pub const OVER: [(Over, &str); 3] = [
    (Over::WholeSong, "Entire song"),
    (Over::TimeSelection, "Time selection"),
    (Over::EachRegion, "Each region"),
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
    /// The request the form makes, `tracks` its stems when it's stems: a
    /// stem's name gets the track's (`$track`) unless the pattern names it,
    /// a region's (`$region`) likewise.
    #[must_use]
    pub fn request(&self, tracks: &[TrackId]) -> RenderRequest {
        let source = match self.heard {
            Heard::Master => Source::Master,
            Heard::Stems => Source::Stems {
                tracks: tracks.iter().copied().collect(),
            },
        };
        let range = match self.over {
            Over::WholeSong => Range::WholeSong,
            Over::TimeSelection => Range::TimeSelection,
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
        if self.heard == Heard::Stems && !pattern.contains("$track") {
            pattern.push_str(" $tracknumber $track");
        }
        RenderRequest {
            source,
            range,
            format: Format {
                sample_rate: self.rate,
                sample: self.sample,
                channels: if self.mono { Channels::Mono } else { Channels::Stereo },
                file_type: FileType::Wav,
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
