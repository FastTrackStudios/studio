//! A window's ruler stack. The primary scale is always visible, first and unique.
use alloc::{format, string::String};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum FrameRate {
    Film23976,
    Film24,
    Pal25,
    Drop2997,
    #[default]
    Video30,
}
impl FrameRate {
    pub fn fps(self) -> f64 {
        match self {
            Self::Film23976 => 24000. / 1001.,
            Self::Film24 => 24.,
            Self::Pal25 => 25.,
            Self::Drop2997 => 30000. / 1001.,
            Self::Video30 => 30.,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum RulerMode {
    #[default]
    Bars,
    Time,
    Frames,
    Samples,
}
impl RulerMode {
    pub const ALL: [Self; 4] = [Self::Bars, Self::Time, Self::Frames, Self::Samples];
    pub fn name(self) -> &'static str {
        match self {
            Self::Bars => "Bars",
            Self::Time => "Time",
            Self::Frames => "Timecode",
            Self::Samples => "Samples",
        }
    }
    /// Non-musical positions. Bars use the tempo map's own meter-aware labels.
    pub fn label(self, seconds: f64, hz: u32, rate: FrameRate) -> String {
        let seconds = seconds.max(0.);
        match self {
            Self::Bars => String::new(),
            Self::Time => {
                let ms = (seconds * 1000. + 0.5) as u64;
                format!("{}:{:02}.{:03}", ms / 60000, ms / 1000 % 60, ms % 1000)
            }
            Self::Samples => format!("{}", (seconds * f64::from(hz) + 0.5) as u64),
            Self::Frames => {
                let fps = (rate.fps() + 0.5) as u64;
                let mut frames = (seconds * rate.fps() + 1e-8) as u64;
                let sep = if rate == FrameRate::Drop2997 {
                    // Nine short minutes per ten-minute cycle. Skip numbers, never frames.
                    frames += 18 * (frames / 17982) + 2 * ((frames % 17982).saturating_sub(2) / 1798);
                    ';'
                } else {
                    ':'
                };
                format!(
                    "{}:{:02}:{:02}{sep}{:02}",
                    frames / fps / 3600,
                    frames / fps / 60 % 60,
                    frames / fps % 60,
                    frames % fps
                )
            }
        }
    }
}

/// How a window's big clock counts: its main line and the smaller one under
/// it, never the same twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Clock {
    pub main: RulerMode,
    pub second: RulerMode,
}
impl Default for Clock {
    fn default() -> Self {
        Self {
            main: RulerMode::Bars,
            second: RulerMode::Time,
        }
    }
}
impl Clock {
    /// The main line counting the next way. One the second line has is
    /// passed over.
    #[must_use]
    pub fn next_main(self) -> Self {
        Self {
            main: after(self.main, self.second),
            ..self
        }
    }
    /// The second line counting the next way, past the main one's.
    #[must_use]
    pub fn next_second(self) -> Self {
        Self {
            second: after(self.second, self.main),
            ..self
        }
    }
}

fn after(mode: RulerMode, taken: RulerMode) -> RulerMode {
    let all = RulerMode::ALL;
    let next = |mode: RulerMode| all[(mode as usize + 1) % all.len()];
    let one = next(mode);
    if one == taken { next(one) } else { one }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Rulers {
    pub main: RulerMode,
    pub rate: FrameRate,
    extra: u8,
}
impl Rulers {
    pub fn rows(self) -> impl Iterator<Item = RulerMode> {
        core::iter::once(self.main).chain(
            RulerMode::ALL
                .into_iter()
                .filter(move |mode| *mode != self.main && self.extra & (1 << *mode as u8) != 0),
        )
    }
    #[must_use]
    pub fn primary(mut self, mode: RulerMode) -> Self {
        self.extra |= 1 << self.main as u8;
        self.main = mode;
        self.extra &= !(1 << mode as u8);
        self
    }
    #[must_use]
    pub fn toggle(mut self, mode: RulerMode) -> Self {
        if self.main == mode {
            if let Some(next) = self.rows().nth(1) {
                self = self.primary(next);
                self.extra &= !(1 << mode as u8);
            }
        } else {
            self.extra ^= 1 << mode as u8;
        }
        self
    }
}
