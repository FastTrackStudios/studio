//! Ignition's first tab, the four ways a person runs the lights from it:
//!
//! 1. **Manual**: nothing programmed and the auto mode off. The person
//!    plays a basic show by hand: a colour, a look, an effect, the master.
//! 2. **Auto**: nothing programmed, the auto mode on. It busks from what it
//!    hears (the playback, this phone's microphone, or an input), at the
//!    energy the lever sets ([`crate::busk`]).
//! 3. **Cues**: a show loaded, not following playback. Its cue list,
//!    stepped by GO.
//! 4. **Synced**: a show loaded, following the playback tracks. It runs on
//!    its own and the person watches it, ready to take over.
//!
//! A show is a file of its own beside the song (`<song>/Ignition/<name>.ignition`),
//! joined into the session as its lighting tracks when it's loaded. Taking
//! over keeps it loaded: the person busks over it (manual or auto) and goes
//! back to it with one press.
//!
//! Pure: the app hands in the song's shows and cues and does what a
//! change asks of the engine (load a show, go to a cue).

use crate::busk::{Busk, BuskPress};

/// Which of the four the page is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    Manual,
    Auto,
    Cues,
    Synced,
}

impl Mode {
    pub const ALL: [Mode; 4] = [Mode::Manual, Mode::Auto, Mode::Cues, Mode::Synced];

    /// The mode of this name, any case.
    #[must_use]
    pub fn named(name: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|mode| mode.name().eq_ignore_ascii_case(name.trim()))
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Mode::Manual => "Manual",
            Mode::Auto => "Auto",
            Mode::Cues => "Cues",
            Mode::Synced => "Synced",
        }
    }
}

/// A cue of a show's list: its name and where it is in the song, seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    pub name: String,
    pub at: f64,
}

/// What the song has to run: the shows it can load (each `.ignition` file,
/// and its own lighting when that's still in the song's text), the one
/// loaded, the cues, and whether there's playback to follow.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shows {
    pub names: Vec<String>,
    pub loaded: Option<String>,
    pub cues: Vec<Cue>,
    /// The song has playback tracks a show can follow.
    pub playback: bool,
}

/// The name the song's own lighting goes by, when it has no file yet.
pub const IN_THE_SONG: &str = "In the song";

/// A colour the manual mode washes the stage in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Colour {
    #[default]
    Warm,
    Red,
    Amber,
    Green,
    Cyan,
    Blue,
    Purple,
    Pink,
}

impl Colour {
    pub const ALL: [Colour; 8] = [
        Colour::Warm,
        Colour::Red,
        Colour::Amber,
        Colour::Green,
        Colour::Cyan,
        Colour::Blue,
        Colour::Purple,
        Colour::Pink,
    ];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Colour::Warm => "Warm",
            Colour::Red => "Red",
            Colour::Amber => "Amber",
            Colour::Green => "Green",
            Colour::Cyan => "Cyan",
            Colour::Blue => "Blue",
            Colour::Purple => "Purple",
            Colour::Pink => "Pink",
        }
    }

    /// How it shows on its swatch.
    #[must_use]
    pub fn hex(self) -> &'static str {
        match self {
            Colour::Warm => "#ffd9a0",
            Colour::Red => "#ff3b3b",
            Colour::Amber => "#ff8000",
            Colour::Green => "#2fd16a",
            Colour::Cyan => "#22d3ee",
            Colour::Blue => "#2f6bff",
            Colour::Purple => "#9b5cff",
            Colour::Pink => "#ff4fb8",
        }
    }
}

/// A look the manual mode puts up: which fixtures do what.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Look {
    #[default]
    Wash,
    Spots,
    Beams,
    Fan,
    Audience,
    Silhouette,
}

impl Look {
    pub const ALL: [Look; 6] = [Look::Wash, Look::Spots, Look::Beams, Look::Fan, Look::Audience, Look::Silhouette];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Look::Wash => "Wash",
            Look::Spots => "Spots",
            Look::Beams => "Beams",
            Look::Fan => "Fan",
            Look::Audience => "Audience",
            Look::Silhouette => "Silhouette",
        }
    }
}

/// An effect over the manual look, to the tapped tempo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fx {
    Pulse,
    Chase,
    Sweep,
    Rainbow,
}

impl Fx {
    pub const ALL: [Fx; 4] = [Fx::Pulse, Fx::Chase, Fx::Sweep, Fx::Rainbow];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Fx::Pulse => "Pulse",
            Fx::Chase => "Chase",
            Fx::Sweep => "Sweep",
            Fx::Rainbow => "Rainbow",
        }
    }
}

/// What the auto mode listens to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Listen {
    /// The session's playback (or what Studio is playing).
    #[default]
    Playback,
    /// This phone's microphone: the room.
    Mic,
    /// An audio input: a feed from the desk.
    Input,
}

impl Listen {
    pub const ALL: [Listen; 3] = [Listen::Playback, Listen::Mic, Listen::Input];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Listen::Playback => "Playback",
            Listen::Mic => "Mic",
            Listen::Input => "Input",
        }
    }
}

/// The steps of the master, 0 (out) to [`MASTER_STEPS`] (full).
pub const MASTER_STEPS: u8 = 10;

/// The page's state.
#[derive(Debug, Clone, PartialEq)]
pub struct Ignition {
    /// The busk's controls: the auto mode, talking, the holds, the tempo.
    pub busk: Busk,
    pub shows: Shows,
    /// Busking over a loaded show; it waits.
    pub taken_over: bool,
    /// The loaded show follows the playback (else its cues are stepped).
    pub synced: bool,
    /// The cue gone to last (none before the first GO).
    pub cue: Option<usize>,
    pub listen: Listen,
    pub colour: Colour,
    pub look: Look,
    pub fx: Option<Fx>,
    /// The strobe, while it's held.
    pub strobe: bool,
    pub master: u8,
}

impl Ignition {
    /// The page for a song with `shows`: its show running (synced when
    /// there's playback to follow), else the busk (the auto mode on).
    #[must_use]
    pub fn new(shows: Shows) -> Self {
        let synced = shows.playback;
        Ignition {
            busk: Busk::default(),
            shows,
            taken_over: false,
            synced,
            cue: None,
            listen: Listen::default(),
            colour: Colour::default(),
            look: Look::default(),
            fx: None,
            strobe: false,
            master: MASTER_STEPS,
        }
    }

    /// The page put in `mode` as the presses would put it: a show's two
    /// only with a show loaded (else it stays as it is).
    pub fn put(&mut self, mode: Mode) {
        match mode {
            Mode::Manual | Mode::Auto => {
                self.taken_over = self.shows.loaded.is_some();
                self.busk.auto = mode == Mode::Auto;
            }
            Mode::Cues | Mode::Synced if self.shows.loaded.is_some() => {
                self.taken_over = false;
                self.synced = mode == Mode::Synced && self.shows.playback;
            }
            Mode::Cues | Mode::Synced => {}
        }
    }

    /// The show running: loaded and not taken over.
    #[must_use]
    pub fn running_show(&self) -> bool {
        self.shows.loaded.is_some() && !self.taken_over
    }

    #[must_use]
    pub fn mode(&self) -> Mode {
        match (self.running_show(), self.synced && self.shows.playback, self.busk.auto) {
            (true, true, _) => Mode::Synced,
            (true, false, _) => Mode::Cues,
            (false, _, true) => Mode::Auto,
            (false, _, false) => Mode::Manual,
        }
    }

    /// The cue at `seconds` into the song: the last one started.
    #[must_use]
    pub fn cue_at(&self, seconds: f64) -> Option<usize> {
        self.shows.cues.iter().rposition(|cue| cue.at <= seconds)
    }

    /// What `press` does, and what the app's to do about it.
    pub fn press(&mut self, press: IgnitionPress) -> Option<Ask> {
        match press {
            IgnitionPress::Busk(busk) => {
                // What it asks of the desk is the app's: `Busk::press` where the busk is shared.
                let _ = self.busk.press(busk);
            }
            IgnitionPress::Load(name) => {
                self.taken_over = false;
                self.cue = None;
                self.synced = self.shows.playback;
                if self.shows.loaded.as_deref() != Some(name.as_str()) {
                    self.shows.loaded = Some(name.clone());
                    return Some(Ask::Load(name));
                }
            }
            // The lights off the show by hand (desync), or back on it
            // (resync): the engine's, so it outlasts a song change.
            IgnitionPress::TakeOver => {
                self.taken_over = true;
                return Some(Ask::Manual(true));
            }
            IgnitionPress::Resume => {
                self.taken_over = false;
                return Some(Ask::Manual(false));
            }
            IgnitionPress::Synced(on) => self.synced = on && self.shows.playback,
            IgnitionPress::Go => {
                let last = self.shows.cues.len().checked_sub(1)?;
                let next = self.cue.map_or(0, |cue| (cue + 1).min(last));
                return self.go(next);
            }
            IgnitionPress::Back => {
                let back = self.cue?.saturating_sub(1);
                return self.go(back);
            }
            IgnitionPress::Cue(n) => return self.go(n),
            IgnitionPress::Listen(listen) => self.listen = listen,
            IgnitionPress::Colour(colour) => self.colour = colour,
            IgnitionPress::Look(look) => self.look = look,
            IgnitionPress::Fx(fx) => self.fx = if self.fx == Some(fx) { None } else { Some(fx) },
            IgnitionPress::Strobe(on) => self.strobe = on,
            IgnitionPress::Master(step) => self.master = step.min(MASTER_STEPS),
        }
        None
    }

    fn go(&mut self, n: usize) -> Option<Ask> {
        let cue = self.shows.cues.get(n)?;
        self.cue = Some(n);
        Some(Ask::Cue(cue.at))
    }
}

/// A press on Ignition's page.
#[derive(Debug, Clone, PartialEq)]
pub enum IgnitionPress {
    Busk(BuskPress),
    /// Load the show of this name (joined into the session as its lighting).
    Load(String),
    /// Busk over the loaded show.
    TakeOver,
    /// Back to the loaded show.
    Resume,
    /// Follow the playback (true) or step the cues (false).
    Synced(bool),
    Go,
    Back,
    Cue(usize),
    Listen(Listen),
    Colour(Colour),
    Look(Look),
    Fx(Fx),
    Strobe(bool),
    Master(u8),
}

/// What a press asks of the app.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// Load this show into the open song.
    Load(String),
    /// Play the lights as they are this many seconds into the song.
    Cue(f64),
    /// The lights by hand alone, off the show (`true`), or synced to it
    /// again where the playhead is (`false`).
    Manual(bool),
}
