//! A macro as its cell draws it: what it reads out, what of the cell is
//! filled, and where a typed value puts it.

use signal::{family, reading};

/// A wet knob's normal level.
pub(crate) const NORMAL: f64 = 0.5;

/// How a knob's place reads and where its fill starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reads {
    /// 0 to 100 %, from the left; 0 is off.
    #[default]
    Level,
    /// 0 to 200 %, from the left, its normal level in the middle.
    Wet,
    /// More or less than at rest, from there.
    Relative,
    /// What it says, from its rest; from the left where it rests at 0.
    Value,
}

impl Reads {
    /// By `signal::reading`'s word. None at all is a relative knob, as a
    /// rig's own macros are; one it doesn't know is a level.
    #[must_use]
    pub fn of(word: &str) -> Reads {
        match word {
            reading::WET => Reads::Wet,
            reading::RELATIVE | "" => Reads::Relative,
            reading::VALUE => Reads::Value,
            _ => Reads::Level,
        }
    }
}

/// A macro as its cell draws it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Knob {
    /// What turning it is told by. Empty: its name.
    pub id: String,
    /// What scripts find it by (`data-macro`).
    pub name: String,
    pub label: String,
    /// CSS.
    pub colour: String,
    /// Where it is, 0 to 1.
    pub value: f64,
    /// Where two taps put it, 0 to 1.
    pub rest: f64,
    pub reads: Reads,
    /// Where its fill starts, 0 to 1. `None`: its rest for a relative knob
    /// and a value, the left for a level and a wet one.
    pub from: Option<f64>,
    /// What it reads in place of the percentage ("+3.0 dB", "90 Hz").
    pub says: Option<String>,
    /// Every effect it moves is off: a level reads off, and still turns from
    /// where it is.
    pub off: bool,
    /// Its effect at work, 0 to 1.
    pub glow: f64,
    /// A gate's level and its threshold, 0 to 1. The threshold goes with the
    /// pointer that turns it.
    pub meter: Option<(f64, f64)>,
    /// There is more behind it: the small arrow.
    pub more: bool,
    /// It is the one that is open, or whose picture is shown: a ring.
    pub open: bool,
    /// The stretch a macro takes it through, 0 to 1 at either end, where it
    /// is a control of an effect: a line along the foot.
    pub sweep: Option<(f64, f64)>,
    /// A control of an effect, not a macro: its name in ink, not in its
    /// colour, and its value larger.
    pub quiet: bool,
}

/// What of a cell is filled, 0 to 1 across.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Fill {
    pub from: f64,
    pub to: f64,
    /// Hatched on from `to` up to here: a wet knob past its normal level.
    pub past: Option<f64>,
}

impl Knob {
    /// What turning it is told by.
    pub(crate) fn told_by(&self) -> &str {
        if self.id.is_empty() { &self.name } else { &self.id }
    }

    /// What it reads with the knob at `at`.
    pub(crate) fn reading(&self, at: f64) -> String {
        if self.is_off() {
            return "off".to_owned();
        }
        if let Some(says) = &self.says {
            return says.clone();
        }
        match (self.reads, self.count(at)) {
            (Reads::Level | Reads::Wet, 0) => "off".to_owned(),
            (Reads::Wet, 200) => "wet".to_owned(),
            (Reads::Level | Reads::Wet, count) => format!("{count}%"),
            (Reads::Relative, count) if count > 0 => format!("+{count}"),
            (Reads::Relative, count) => count.to_string(),
            (Reads::Value, _) => format!("{}%", rounded(at * 100.0)),
        }
    }

    /// Where the cell shows it: where a pointer has it (`held`), else where it
    /// is. A level whose effects are all off is at nothing.
    pub(crate) fn shown(&self, held: Option<f64>) -> f64 {
        if self.is_off() {
            return 0.0;
        }
        held.unwrap_or(self.value).clamp(0.0, 1.0)
    }

    /// Whether it does nothing at `at`: it reads faint, with no tick of its own.
    pub(crate) fn is_idle(&self, at: f64) -> bool {
        self.count(at) == 0
    }

    pub(crate) fn fill(&self, at: f64) -> Fill {
        let start = self.start();
        let (from, to) = (at.min(start), at.max(start));
        match self.reads {
            Reads::Wet => Fill {
                from: from.min(NORMAL),
                to: to.min(NORMAL),
                past: (at > NORMAL).then_some(at),
            },
            Reads::Level | Reads::Relative | Reads::Value => Fill { from, to, past: None },
        }
    }

    /// Where the tick beside its value's stands: a wet knob's normal level,
    /// else where the fill starts. None at the left edge.
    pub(crate) fn tick(&self) -> Option<f64> {
        let at = match self.reads {
            Reads::Wet => self.from.unwrap_or(NORMAL),
            Reads::Level | Reads::Relative | Reads::Value => self.start(),
        };
        (at > 0.0).then_some(at)
    }

    /// Where its fill starts.
    fn start(&self) -> f64 {
        let own = match self.reads {
            Reads::Level | Reads::Wet => 0.0,
            Reads::Relative | Reads::Value => self.rest,
        };
        self.from.unwrap_or(own).clamp(0.0, 1.0)
    }

    /// How far on it is at `at`, in the steps it's read in.
    fn count(&self, at: f64) -> i32 {
        rounded(match self.reads {
            Reads::Level => at * 100.0,
            Reads::Wet => at * 200.0,
            Reads::Relative | Reads::Value => (at - self.start()) * 200.0,
        })
    }

    fn is_off(&self) -> bool {
        self.off && self.reads == Reads::Level
    }
}

fn rounded(count: f64) -> i32 {
    #[allow(clippy::cast_possible_truncation)]
    let whole = count.round() as i32;
    whole
}

/// The colour of what lies about `hz` in the sound, from the lowest's red to
/// the highest's violet, as an EQ's picture has them.
#[must_use]
pub fn colour_at(hz: f64) -> &'static str {
    const UNDER: [(f64, &str); 7] = [
        (70.0, "#ff7a5c"),
        (180.0, "#ff9f4a"),
        (450.0, "#ffc94d"),
        (1_000.0, "#a8dc5a"),
        (2_200.0, "#4fd9a0"),
        (4_500.0, "#4fcbf0"),
        (9_000.0, "#6aa9ff"),
    ];
    UNDER.iter().find(|(top, _)| hz < *top).map_or("#a08bff", |(_, colour)| colour)
}

/// The colour of a family of macros, by `signal::family`'s word; grey for one
/// it doesn't know.
#[must_use]
pub fn colour(family: &str) -> &'static str {
    match family {
        family::DYNAMICS => "#facc15",
        family::LOW => "#ff7a5c",
        family::HIGH => "#6aa9ff",
        family::DRIVE => "#ff5a4a",
        family::MOTION => "#a3e635",
        family::ECHO => "#4f9dff",
        family::SPACE => "#a873ff",
        family::LEVEL => "#fafaf9",
        _ => "#94a3b8",
    }
}

/// What `knob` reads where it is ("50%", "off", "wet", "-20", "+3.0 dB").
#[must_use]
pub fn readout(knob: &Knob) -> String {
    knob.reading(knob.shown(None))
}

/// Where what's typed puts `knob`, 0 to 1, typed as its cell reads out ("50",
/// "50%", "off", "wet", "-20"). `None` where it's no value, and for a bare
/// number where the knob says its own ("90 Hz"): that is in its unit, which
/// only whoever wrote it can read.
#[must_use]
pub fn typed(knob: &Knob, text: &str) -> Option<f64> {
    let text = text.trim();
    let share = text.strip_suffix('%');
    let number = match share.unwrap_or(text).trim().to_ascii_lowercase().as_str() {
        "off" => 0.0,
        "wet" if knob.reads == Reads::Wet => 200.0,
        _ if knob.says.is_some() && share.is_none() => return None,
        // A minus as a phone's keyboard may write it.
        number => number
            .replace('\u{2212}', "-")
            .parse::<f64>()
            .ok()
            .filter(|number| number.is_finite())?,
    };
    let to = match knob.reads {
        Reads::Relative => knob.start() + number / 200.0,
        Reads::Wet => number / 200.0,
        Reads::Level | Reads::Value => number / 100.0,
    };
    Some(to.clamp(0.0, 1.0))
}
