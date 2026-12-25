//! Busking the lights live: a saved look plays at the energy the lever
//! sets and the focus switched (the whole band, the lead vocalists), in
//! the colours of the preset dialled; over it, by meaning, a HIT, a BUILD
//! and a FILL (`crate::live_fx`); the band's STOP (a stop effect, then the
//! stage low until let go) and STOP GROOVE (frozen, ringing down); the
//! ENDING (tapped: a final hit, dark, the walk-in back up; held: the stage
//! swells until let go, a press again in the meantime a final hit, the
//! swell going on); half or double time; the stage held (walk-in, blue or
//! black out).
//!
//! **GO MODE** ([`GoMode`]): the STATE presses (the look, the energy, the
//! focus, the colour preset and next colour, the Macros page's palette and
//! FX picks) land at once, on the next downbeat, or build up a [`Pending`]
//! state that lands on GO (or when a fill is let go, a build ends, the
//! ending is let go). Everything else is REALTIME and acts on what's live
//! now: hits, builds, fills, stops, the ending, half and double time, the
//! holds. So the person is never frozen while setting up the next look.
//!
//! What's here is the controls' state and what each press asks of the
//! desk ([`Drive`]), the same on a phone and a desktop; [`Busk::tick`]
//! moves what runs on time (a build over its length, the groove's decay,
//! the ending's steps, a colour waiting for the downbeat). Times are
//! milliseconds on one clock the app gives. The app turns each [`Drive`]
//! into `playback.*` and `desk.*` actions (`features/lighting/WIRING.md`,
//! "Busking").

use crate::desk::DeskPress;
use crate::live_fx::{Build, FxItem, Hits, Tagged};

/// When a state press lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum GoMode {
    /// At once.
    #[default]
    Immediate,
    /// On the next downbeat (at once with no tempo).
    NextBeat,
    /// Kept until GO.
    Queued,
}

impl GoMode {
    pub const ALL: [GoMode; 3] = [GoMode::Immediate, GoMode::NextBeat, GoMode::Queued];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            GoMode::Immediate => "Immediate",
            GoMode::NextBeat => "Next-Beat",
            GoMode::Queued => "Queued",
        }
    }

    /// The mode after it, as the button cycles.
    #[must_use]
    pub fn next(self) -> GoMode {
        match self {
            GoMode::Immediate => GoMode::NextBeat,
            GoMode::NextBeat => GoMode::Queued,
            GoMode::Queued => GoMode::Immediate,
        }
    }
}

/// A state press: what GO MODE defers.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Change {
    /// A saved look, or none.
    Look(Option<String>),
    /// The energy fader, 0 to 1.
    Energy(f32),
    /// The focus fader, 0 (dark) to 1 (all).
    Focus(f32),
    Preset(usize),
    NextColour,
    /// The lead points (the venue's focus points), by name.
    Leads(Vec<String>),
    /// The Macros page's presses (a palette or an effect selected, a level).
    Desk(Vec<DeskPress>),
    /// BACK: the committed state before this one.
    Back,
}

/// The state presses waiting: the look, energy, focus and preset they
/// change to (the last of each), the next colours stepped, the desk's
/// presses in order.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct Pending {
    pub look: Option<Option<String>>,
    pub energy: Option<f32>,
    pub focus: Option<f32>,
    pub preset: Option<usize>,
    pub next_colours: usize,
    pub leads: Option<Vec<String>>,
    pub desk: Vec<DeskPress>,
    /// BACK pressed: the state before, over the rest.
    pub back: bool,
}

impl Pending {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Pending::default()
    }

    fn add(&mut self, change: Change) {
        match change {
            Change::Look(look) => self.look = Some(look),
            Change::Energy(energy) => self.energy = Some(energy),
            Change::Focus(focus) => self.focus = Some(focus),
            Change::Preset(preset) => {
                self.preset = Some(preset);
                self.next_colours = 0;
            }
            Change::NextColour => self.next_colours += 1,
            Change::Leads(leads) => self.leads = Some(leads),
            Change::Desk(presses) => self.desk.extend(presses),
            Change::Back => self.back = true,
        }
    }

    /// Whether `entry` of `column` is selected among the desk's presses
    /// waiting (its badge).
    #[must_use]
    pub fn selects(&self, column: u32, entry: u32) -> bool {
        self.desk.contains(&DeskPress::Select { column, entry })
    }

    /// How many things wait, for a badge.
    #[must_use]
    pub fn count(&self) -> usize {
        usize::from(self.look.is_some())
            + usize::from(self.energy.is_some())
            + usize::from(self.focus.is_some())
            + usize::from(self.preset.is_some())
            + usize::from(self.leads.is_some())
            + usize::from(self.back)
            + self.next_colours
            + self.desk.len()
    }
}

/// The energy levels until the desk names its own, calmest first: the
/// lever's stops.
pub const ENERGIES: [&str; 4] = ["Chill", "Standard", "Energetic", "Crazy"];

/// The levels as owned names.
#[must_use]
pub fn default_levels() -> Vec<String> {
    ENERGIES.iter().map(|name| (*name).to_owned()).collect()
}

/// How much of the band the front light shows: the focus fader's five
/// marks, in order, evenly ([`Focus::at`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum Focus {
    /// No front light on the band.
    Dark,
    /// Back and side light only, faces dark.
    Silhouette,
    /// A low general front wash.
    Ambient,
    /// The lead points lit, the rest at ambient or lower.
    Lead,
    /// The whole band lit.
    #[default]
    All,
}

impl Focus {
    pub const ALL: [Focus; 5] = [Focus::Dark, Focus::Silhouette, Focus::Ambient, Focus::Lead, Focus::All];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Focus::Dark => "Dark",
            Focus::Silhouette => "Silhouette",
            Focus::Ambient => "Ambient",
            Focus::Lead => "Lead",
            Focus::All => "All",
        }
    }

    /// Its place on the focus fader, 0 to 1.
    #[must_use]
    pub fn at(self) -> f32 {
        Focus::ALL.iter().position(|f| *f == self).unwrap_or(4) as f32 / 4.0
    }

    /// The step nearest `value` on the fader.
    #[must_use]
    pub fn nearest(value: f32) -> Focus {
        Focus::ALL[((value.clamp(0.0, 1.0) * 4.0).round() as usize).min(4)]
    }
}

/// What the stage view draws: the room (LIVE), the room with what's
/// pending (QUEUED), or nothing new: it stops following the room, hits
/// audition there (BLIND).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum View {
    #[default]
    Live,
    Queued,
    Blind,
}

impl View {
    pub const ALL: [View; 3] = [View::Live, View::Queued, View::Blind];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            View::Live => "Live",
            View::Queued => "Queued",
            View::Blind => "Blind",
        }
    }
}

/// How long a state change takes to land: a snap, seconds, or beats (at
/// the tapped tempo).
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum Crossfade {
    #[default]
    Snap,
    Seconds(f32),
    Beats(f32),
}

/// The crossfades the control offers.
pub const CROSSFADES: [Crossfade; 6] = [
    Crossfade::Snap,
    Crossfade::Seconds(0.5),
    Crossfade::Seconds(1.0),
    Crossfade::Seconds(2.0),
    Crossfade::Seconds(4.0),
    Crossfade::Beats(4.0),
];

impl Crossfade {
    #[must_use]
    pub fn name(self) -> String {
        match self {
            Crossfade::Snap => "Snap".to_owned(),
            Crossfade::Seconds(s) => format!("{s}s"),
            Crossfade::Beats(b) => format!("{b} beats"),
        }
    }
}

/// The busk's masters: the grand master, every effect's size and speed.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Masters {
    pub intensity: f32,
    pub fx_size: f32,
    /// A quarter to four times.
    pub fx_speed: f32,
}

impl Default for Masters {
    fn default() -> Self {
        Masters {
            intensity: 1.0,
            fx_size: 1.0,
            fx_speed: 1.0,
        }
    }
}

/// Which master.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Master {
    Intensity,
    FxSize,
    FxSpeed,
}

/// A committed state BACK returns to.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Committed {
    pub look: Option<String>,
    pub energy: f32,
    pub focus: f32,
    pub preset: usize,
    pub colour: usize,
    pub leads: Vec<String>,
}

/// The states BACK can go back through, at most.
const HISTORY: usize = 16;

/// The stage held in a state of its own, over the looks: the walk-in look
/// (the room as the audience comes in), a dim blue (seen to move about
/// in, between songs), or all of it off. Each is the saved look of its
/// name when the show has one ([`Hold::name`]), else made from the desk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Hold {
    WalkIn,
    BlueOut,
    BlackOut,
}

impl Hold {
    /// Every hold, as the chips show them.
    pub const ALL: [Hold; 3] = [Hold::WalkIn, Hold::BlueOut, Hold::BlackOut];

    /// Its name, and the name of the saved look it plays.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Hold::WalkIn => "Walk-in",
            Hold::BlueOut => "Blue out",
            Hold::BlackOut => "Black out",
        }
    }
}

/// How much of the song's own lighting plays under the busk (the
/// Console's "Song cues"; the engine's `playback::SongCues`): all of it
/// (its next press of a column takes back what the busk holds), its hits
/// only (the busk keeps the rest until handed back), or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum SongCues {
    #[default]
    All,
    Hits,
    Off,
}

impl SongCues {
    pub const ALL: [SongCues; 3] = [SongCues::All, SongCues::Hits, SongCues::Off];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            SongCues::All => "All",
            SongCues::Hits => "Hits",
            SongCues::Off => "Off",
        }
    }
}

/// Every running effect's speed against the tapped tempo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum TimeScale {
    #[default]
    Normal,
    Half,
    Double,
}

impl TimeScale {
    #[must_use]
    pub fn factor(self) -> f32 {
        match self {
            TimeScale::Normal => 1.0,
            TimeScale::Half => 0.5,
            TimeScale::Double => 2.0,
        }
    }
}

/// How long the ending's steps take, beats.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Ending {
    /// A tapped ending's final hit, held.
    pub hit: f64,
    /// Dark before the walk-in.
    pub dark: f64,
    /// The walk-in's fade up.
    pub fade: f64,
}

impl Default for Ending {
    fn default() -> Self {
        Ending {
            hit: 2.0,
            dark: 4.0,
            fade: 4.0,
        }
    }
}

/// An ending held shorter than this is a tap, milliseconds.
pub const ENDING_TAP_MS: f64 = 300.0;
/// An ending pressed again within this of letting go goes on (a final hit,
/// the swell on), milliseconds.
pub const ENDING_CHAIN_MS: f64 = 400.0;
/// Where a swell starts, 0 to 1.
pub const SWELL_START: f32 = 0.5;

/// STOP's effect plays this many beats…
pub const STOP_BEATS: f64 = 1.0;
/// A hit or a fill plays at least this long: a tap's release waits for it,
/// milliseconds (owner, 2026-12-15: a tap fired a flash too short to see).
pub const HIT_PLAYS_FOR_MS: f64 = 600.0;
/// …then the stage sits at this share of its intensity until let go.
pub const STOP_LOW: f32 = 0.25;
/// The settle waits this long after the stop effect lets go, so the frame
/// it freezes has the look, not the effect, milliseconds.
const SETTLE_MS: f64 = 120.0;

/// The ending held.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EndingHeld {
    pub since: f64,
    /// The swell playing, and how big.
    pub swell: Option<FxItem>,
    pub strength: f32,
    /// Pressed again since it started (the swell, crash, swell of a band).
    pub chained: bool,
}

/// STOP GROOVE rings down to this share of its intensity…
pub const GROOVE_SUSTAIN: f32 = 0.2;
/// …falling by about two thirds every this many beats.
pub const GROOVE_BEATS: f64 = 2.0;

/// The tempo used for beats when none is tapped, beats a minute.
pub const UNTAPPED_BPM: f64 = 120.0;

/// Beats a bar, for a downbeat.
pub const BEATS_A_BAR: f64 = 4.0;

/// The slowest and fastest tempo a tap or a ×2 / ÷2 gives, beats a minute.
pub const SLOWEST_BPM: f64 = 40.0;
pub const FASTEST_BPM: f64 = 240.0;

/// Taps further apart than this start a new count, milliseconds.
const TAP_GAP_MS: f64 = 2_000.0;

/// The taps a tempo is averaged over, at most.
const TAPS_KEPT: usize = 5;

/// What a person took from AUTO's plan (pressed while AUTO plays): the
/// Console marks it "you", Follow plan gives it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct Taken {
    pub look: bool,
    pub energy: bool,
    pub focus: bool,
}

impl Taken {
    #[must_use]
    pub fn any(self) -> bool {
        self.look || self.energy || self.focus
    }
}

/// The busk's controls as they stand.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Busk {
    /// The auto mode picks the looks; off, they hold.
    pub auto: bool,
    /// Talking: the library's talking light (a white key on the talking
    /// point, the audience and the house up) laid over whatever plays, at
    /// its own level whatever the energy and the focus ([`crate::talking`]).
    pub talking: bool,
    /// The stage held (walk-in, blue or black out), over everything.
    pub hold: Option<Hold>,
    /// It was pressed (else an ending brought it).
    #[serde(default)]
    pub hold_pressed: bool,
    /// The energy fader, 0 to 1 (a look's steps are read at it).
    pub energy: f32,
    /// The focus fader, 0 (dark) to 1 (all).
    pub focus: f32,
    /// Where lead is now: the venue's focus points, by name.
    pub leads: Vec<String>,
    /// What the stage view draws.
    pub view: View,
    /// The hit auditioned in BLIND: the next live hit when BLIND is left.
    pub audition: Option<FxItem>,
    /// How long a state change takes to land.
    pub crossfade: Crossfade,
    pub masters: Masters,
    /// The committed states before this one, the last newest.
    pub history: Vec<Committed>,
    /// AUTO's planner: its queued next look.
    pub planner: crate::auto::Auto,
    /// AUTO follows the song's plan (its session's), not the planner's
    /// picks: AUTO's Plan mode.
    pub plan_mode: bool,
    /// The song's plan, played.
    #[serde(skip)]
    pub plan: crate::plan_player::PlanPlayer,
    /// What a person took from AUTO since it last followed the plan.
    pub taken: Taken,
    /// The saved look playing, by name.
    pub look: Option<String>,
    /// When a state press lands.
    pub go: GoMode,
    /// The state presses waiting, and (next beat) when they land.
    pub pending: Pending,
    pub pending_at: Option<f64>,
    /// The hit held down.
    pub hit: Option<FxItem>,
    /// The hits played lately, so the next varies.
    pub hits: Hits,
    /// The build firing.
    pub build: Option<Build>,
    /// The length the next build runs to full over, bars; none: the fader.
    pub build_length: Option<f32>,
    /// The fill held.
    pub fill: Option<FxItem>,
    /// STOP held: its stop effect.
    pub stop: Option<FxItem>,
    /// The stops played lately, so the next varies.
    pub stops: Hits,
    /// STOP GROOVE held, since when, and how many beats its ring falls
    /// by two thirds in.
    pub groove: Option<f64>,
    pub groove_beats: f64,
    /// The ending held.
    pub ending: Option<EndingHeld>,
    /// The ending let go: when its end goes on unless pressed again.
    pub ending_tail: Option<f64>,
    pub ending_times: Ending,
    /// The colour preset dialled (its place among the desk's) and the
    /// colour of it the scheme's first slot has.
    pub preset: usize,
    pub colour: usize,
    /// NEXT COLOUR waits for the next hit, not the downbeat.
    pub colour_on_hit: bool,
    /// A NEXT COLOUR waiting for the next hit.
    pub colour_waiting: bool,
    pub time: TimeScale,
    pub bpm: f64,
    /// When the last tap fell (the beat's phase); none: never tapped.
    pub beat: Option<f64>,
    /// Beats a bar, for the downbeat (the meter).
    pub beats_a_bar: f64,
    /// The tempo and the beat (ms) a build or a groove runs at.
    timed: Option<(f64, f64)>,
    /// The build is AUTO's.
    #[serde(default)]
    pub(crate) auto_build: bool,
    /// The section the auto mode is on, stepped by hand.
    pub section: i64,
    /// What's to happen on time (the ending's steps), soonest first.
    pub due: Vec<(f64, Drive)>,
    /// How much of the song's own lighting plays under the busk.
    #[serde(default)]
    pub cues: SongCues,
    /// The latest taps' times, milliseconds, oldest first.
    taps: Vec<f64>,
}

impl Default for Busk {
    /// No hold: the programmed show is what the stage shows (a hold over
    /// it, Walk-in included, only while someone holds it). AUTO off: the
    /// operator turns it on.
    fn default() -> Self {
        Busk {
            auto: false,
            talking: false,
            hold: None,
            hold_pressed: false,
            energy: 1.0 / 3.0,
            focus: 1.0,
            leads: Vec::new(),
            view: View::Live,
            audition: None,
            crossfade: Crossfade::Snap,
            masters: Masters::default(),
            history: Vec::new(),
            planner: crate::auto::Auto::default(),
            plan_mode: false,
            plan: crate::plan_player::PlanPlayer::default(),
            taken: Taken::default(),
            look: None,
            go: GoMode::Immediate,
            pending: Pending::default(),
            pending_at: None,
            hit: None,
            hits: Hits::default(),
            build: None,
            build_length: None,
            fill: None,
            stop: None,
            stops: Hits::default(),
            groove: None,
            groove_beats: GROOVE_BEATS,
            ending: None,
            ending_tail: None,
            ending_times: Ending::default(),
            preset: 0,
            colour: 0,
            colour_on_hit: false,
            colour_waiting: false,
            time: TimeScale::Normal,
            bpm: 120.0,
            beat: None,
            beats_a_bar: BEATS_A_BAR,
            timed: None,
            auto_build: false,
            section: 0,
            due: Vec::new(),
            cues: SongCues::All,
            taps: Vec::new(),
        }
    }
}

/// A press on the busk's controls. Those that happen on time say when
/// (`at`, milliseconds on the app's clock).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum BuskPress {
    Auto,
    /// AUTO's mode: the song's plan, or the planner's picks.
    PlanMode,
    /// Follow plan: what a person took goes back to the plan.
    FollowPlan,
    /// The Talking toggle: the talking light laid over the stage, or taken
    /// off it.
    Talking,
    /// Walk-in, blue or black out; pressed again, the stage comes back.
    Hold(Hold),
    /// A state press, landing as GO MODE says, `at` now.
    Change {
        change: Change,
        at: f64,
    },
    /// GO MODE's next mode.
    GoMode,
    /// GO MODE set.
    SetGoMode(GoMode),
    /// What the stage view draws.
    View(View),
    /// BLIND: the next hit of `palette` (after the one auditioned) shown
    /// on the stage view alone.
    Audition {
        palette: Vec<Tagged>,
    },
    Crossfade(Crossfade),
    /// A master moved: intensity and size 0 to 1, speed ¼ to 4.
    Master(Master, f32),
    /// What's pending lands now.
    Go,
    /// What's pending forgotten.
    ClearPending,
    /// Changes landed now, whatever GO MODE says (AUTO firing its look).
    Land(Vec<Change>),
    /// A hit down (`Some`: the one picked) or let go.
    Hit {
        item: Option<Tagged>,
        at: f64,
    },
    /// A build fired (it runs over the length set, or on the fader).
    Build {
        item: FxItem,
        at: f64,
    },
    /// The build's fader: firing, it takes the build by hand.
    BuildFader(f32),
    /// The length the next build runs over, bars; none: the fader's.
    BuildLength(Option<f32>),
    /// The build stopped.
    BuildEnd,
    /// A fill held (`Some`) or let go.
    Fill(Option<FxItem>),
    /// STOP held (`Some`: the stop effect picked) or let go.
    Stop {
        item: Option<Tagged>,
        at: f64,
    },
    /// STOP GROOVE held or let go.
    Groove {
        down: bool,
        at: f64,
    },
    /// How long STOP GROOVE rings, beats for two thirds of its fall.
    GrooveBeats(f64),
    /// The ending pressed: the swell it plays held, and the final hit it
    /// fires when it's a press again.
    EndingDown {
        swell: Option<FxItem>,
        final_hit: Option<Tagged>,
        at: f64,
    },
    /// The ending let go, with the final hit a tap fires.
    EndingUp {
        final_hit: Option<Tagged>,
        at: f64,
    },
    /// How big the swell is, 0 to 1.
    Swell(f32),
    /// NEXT COLOUR (a [`Change::NextColour`] landing) waits for the next
    /// hit instead.
    ColourOnHit,
    /// Half or double time (pressed again: back to normal).
    Time(TimeScale),
    /// A tap, at this many milliseconds on the app's clock.
    Tap(f64),
    /// DOWNBEAT: beat one is now, the tempo as it is.
    Downbeat(f64),
    /// The meter: beats a bar.
    Meter(f64),
    Double,
    Half,
    /// The section after (1) or before (-1).
    Section(i64),
    /// How much of the song's own lighting plays under the busk.
    SongCues(SongCues),
    /// Back to the song: the busk lets go of everything (no look, no hold,
    /// no talking light, AUTO off, nothing waiting) and the song's own
    /// lighting plays, all of it, at once.
    BackToSong,
    /// Everything held or running let go: hits, fills, builds, stops, and an
    /// ending on its way called off.
    LetGo,
    /// The ending held called off, the look back up: whoever held it is gone.
    EndingOff,
}

/// What the busk asks of the desk, in order.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Drive {
    /// The stage held: the saved look of the hold's name, else one made
    /// from the desk, fading up over `fade` seconds.
    Hold {
        hold: Hold,
        fade: f32,
    },
    /// The saved look `look` at the `energy` and `focus` faders, its
    /// columns fading in over `fade` seconds.
    Look {
        look: String,
        energy: f32,
        focus: f32,
        fade: f32,
    },
    /// No look and no hold: every column given back.
    Release,
    /// A hold let go: its columns alone given back (to the show, or to
    /// whatever the busk held under it), the show seen again.
    HoldOff {
        hold: Hold,
    },
    /// The talking light laid over the stage (`true`), at its own level
    /// whatever the energy and focus, or taken off it (`false`). On, it
    /// goes back over the stage after every drive that replaces the stage
    /// ([`Drive::replaces_stage`]).
    Talking(bool),
    /// A hit, a fill: down, or let go.
    Hit {
        item: FxItem,
        down: bool,
    },
    Fill {
        item: FxItem,
        down: bool,
    },
    /// A build at `strength` (0 to 1); fired at its first.
    Build {
        item: FxItem,
        strength: f32,
    },
    BuildEnd {
        item: FxItem,
    },
    /// The stage frozen with its intensity at a level; none: let go.
    Freeze(Option<f32>),
    /// Colour `colour` of preset `preset` in the scheme's first slot, the
    /// next in the second, and on.
    Colour {
        preset: usize,
        colour: usize,
    },
    /// Every running effect's speed times this.
    Speed(f32),
    /// The Macros page's presses, landed.
    Desk(Vec<DeskPress>),
    /// The lead points now (movers on lead aim there, the front lights
    /// covering them come up at LEAD focus).
    Leads(Vec<String>),
    /// What the stage view draws.
    View(View),
    /// A hit shown on the stage view alone (BLIND).
    Audition(FxItem),
    /// The masters now.
    Masters(Masters),
    /// How much of the song's lighting plays under what the busk holds
    /// (the desk's columns locked against its next press, or let be).
    SongCues(SongCues),
}

impl Drive {
    /// It sets the whole stage again (a look, a hold, everything given
    /// back, the front layer for the leads): the talking light, when on,
    /// is laid over it again after.
    #[must_use]
    pub fn replaces_stage(&self) -> bool {
        matches!(self, Drive::Hold { .. } | Drive::Look { .. } | Drive::Release | Drive::Leads(_))
    }
}

/// What the stop effect, a final hit or the ending's walk-in asks.
fn hit(item: &FxItem, down: bool) -> Drive {
    Drive::Hit { item: item.clone(), down }
}

impl Busk {
    /// AUTO's planner picks no more: the fill it holds let go.
    fn planner_off(&mut self) -> Vec<Drive> {
        match self.planner.let_go() {
            Some(item) if self.fill.as_ref() == Some(&item) => self.press(BuskPress::Fill(None)),
            _ => Vec::new(),
        }
    }

    /// What `press` does to the controls, and what it asks of the desk.
    pub fn press(&mut self, press: BuskPress) -> Vec<Drive> {
        let mut out = Vec::new();
        match press {
            BuskPress::Auto => {
                self.auto = !self.auto;
                if self.auto {
                    // The plan's section is pressed, whatever was up.
                    self.plan.follow();
                } else {
                    out.extend(self.planner_off());
                }
            }
            BuskPress::PlanMode => {
                self.plan_mode = !self.plan_mode;
                out.extend(self.planner_off());
                self.plan.follow();
                self.taken = Taken::default();
            }
            BuskPress::FollowPlan => {
                self.plan.follow();
                self.taken = Taken::default();
            }
            BuskPress::Talking => {
                self.talking = !self.talking;
                out.push(Drive::Talking(self.talking));
                if !self.talking {
                    // What plays, driven again over the columns it gave back.
                    match self.hold {
                        Some(hold) => out.push(Drive::Hold { hold, fade: 0.0 }),
                        None => out.extend(self.back(false)),
                    }
                }
            }
            // Let go: the hold's locked columns released (to the show), then
            // the look that played before, if one did.
            BuskPress::Hold(hold) if self.hold == Some(hold) => {
                self.hold = None;
                out.extend(self.call_off_ending());
                out.push(Drive::HoldOff { hold });
                out.extend(self.back(false));
            }
            BuskPress::Hold(hold) => {
                out.extend(self.call_off_ending());
                // A frozen stage is laid over everything: a black out under
                // STOP would show nothing.
                if self.freezing() {
                    out.extend(self.transport_started());
                }
                if let Some(was) = self.hold.replace(hold) {
                    out.push(Drive::HoldOff { hold: was });
                }
                self.hold_pressed = true;
                // A look waiting for the downbeat waits on: landing by itself
                // it would take this off again.
                self.pending_at = None;
                out.push(Drive::Hold { hold, fade: 0.0 });
            }
            BuskPress::Change { change, at } => match (self.took(&change), self.go, self.next_downbeat(at)) {
                ((), GoMode::Immediate, _) | ((), GoMode::NextBeat, None) => {
                    let mut now = Pending::default();
                    now.add(change);
                    out.extend(self.land(now, true));
                }
                ((), GoMode::NextBeat, Some(downbeat)) => {
                    self.pending.add(change);
                    self.pending_at = Some(downbeat);
                }
                ((), GoMode::Queued, _) => self.pending.add(change),
            },
            BuskPress::SetGoMode(mode) => {
                self.go = mode;
                if mode == GoMode::Immediate {
                    out.extend(self.go_now());
                }
            }
            BuskPress::View(view) => {
                if self.view == View::Blind && view != View::Blind {
                    // The next live hit is the last auditioned: kept in
                    // `audition` until then.
                }
                self.view = view;
                out.push(Drive::View(view));
            }
            BuskPress::Audition { palette } => {
                let after = self
                    .audition
                    .as_ref()
                    .and_then(|now| palette.iter().position(|each| each.item == *now))
                    .map_or(0, |at| at + 1);
                if let Some(next) = palette.get(after % palette.len().max(1)) {
                    self.audition = Some(next.item.clone());
                    out.push(Drive::Audition(next.item.clone()));
                }
            }
            BuskPress::Crossfade(crossfade) => self.crossfade = crossfade,
            BuskPress::SongCues(cues) => {
                self.cues = cues;
                out.push(Drive::SongCues(cues));
            }
            BuskPress::BackToSong => {
                if self.talking {
                    self.talking = false;
                    out.push(Drive::Talking(false));
                }
                out.extend(self.let_go());
                self.look = None;
                self.hold = None;
                self.auto = false;
                self.pending = Pending::default();
                self.pending_at = None;
                self.cues = SongCues::All;
                out.push(Drive::Release);
                out.push(Drive::SongCues(SongCues::All));
            }
            BuskPress::LetGo => out.extend(self.let_go()),
            BuskPress::EndingOff => {
                out.extend(self.look_after_ending());
                let swell = self.ending.take().and_then(|ending| ending.swell);
                out.extend(swell.map(|item| Drive::BuildEnd { item }));
                self.ending_tail = None;
            }
            BuskPress::Master(master, value) => {
                match master {
                    Master::Intensity => self.masters.intensity = value.clamp(0.0, 1.0),
                    Master::FxSize => self.masters.fx_size = value.clamp(0.0, 1.0),
                    Master::FxSpeed => self.masters.fx_speed = value.clamp(0.25, 4.0),
                }
                out.push(Drive::Masters(self.masters));
            }
            BuskPress::GoMode => {
                self.go = self.go.next();
                // Leaving the queue, what waits lands as the new mode would.
                if self.go == GoMode::Immediate {
                    out.extend(self.go_now());
                }
            }
            BuskPress::Go => out.extend(self.go_now()),
            BuskPress::Land(changes) => {
                let mut now = Pending::default();
                for change in changes {
                    now.add(change);
                }
                out.extend(self.land(now, true));
            }
            BuskPress::ClearPending => {
                self.pending = Pending::default();
                self.pending_at = None;
            }
            BuskPress::Hit { item: Some(tagged), at } => {
                if let Some(was) = self.hit.take() {
                    out.push(Drive::Hit { item: was, down: false });
                }
                // Out of BLIND, the hit auditioned there plays first.
                let item = match self.audition.take() {
                    Some(auditioned) if self.view != View::Blind => auditioned,
                    kept => {
                        self.audition = kept;
                        tagged.item.clone()
                    }
                };
                self.hits.played(item.clone(), at, &[tagged]);
                self.hit = Some(item.clone());
                out.push(Drive::Hit { item, down: true });
                if self.colour_waiting {
                    out.extend(self.next_colour());
                }
            }
            BuskPress::Hit { item: None, .. } => {
                if let Some(item) = self.hit.take() {
                    out.push(Drive::Hit { item, down: false });
                }
            }
            BuskPress::Build { item, at } => {
                out.extend(self.end_build(false));
                let build = Build {
                    item: item.clone(),
                    strength: 0.0,
                    length: self.build_length,
                    started: at,
                };
                out.push(Drive::Build { item, strength: 0.0 });
                self.build = Some(build);
                self.auto_build = false;
                self.timed = Some((self.bpm, self.beat_ms()));
            }
            BuskPress::BuildFader(value) => {
                let value = value.clamp(0.0, 1.0);
                if let Some(build) = &mut self.build {
                    build.length = None;
                    build.strength = value;
                    out.push(Drive::Build {
                        item: build.item.clone(),
                        strength: value,
                    });
                }
            }
            BuskPress::BuildLength(bars) => self.build_length = bars.filter(|bars| *bars > 0.0),
            BuskPress::BuildEnd => out.extend(self.end_build(true)),
            BuskPress::Fill(Some(item)) => {
                if let Some(was) = self.fill.replace(item.clone()) {
                    out.push(Drive::Fill { item: was, down: false });
                }
                out.push(Drive::Fill { item, down: true });
            }
            BuskPress::Fill(None) => {
                if let Some(item) = self.fill.take() {
                    out.push(Drive::Fill { item, down: false });
                    out.extend(self.go_to_queued());
                }
            }
            BuskPress::Stop { item: Some(tagged), at } => {
                out.extend(self.let_stop_go());
                let item = tagged.item.clone();
                self.stops.played(item.clone(), at, &[tagged]);
                self.stop = Some(item.clone());
                out.push(hit(&item, true));
                // Not before the effect lets go, on a fast song either: the
                // freeze after it would keep the stage it cut.
                let up = at + (STOP_BEATS * self.beat_ms()).max(HIT_PLAYS_FOR_MS);
                self.schedule(up, hit(&item, false));
                self.schedule(up + SETTLE_MS, Drive::Freeze(Some(STOP_LOW)));
            }
            BuskPress::Stop { item: None, .. } => out.extend(self.let_stop_go()),
            BuskPress::Groove { down: true, at } => {
                self.groove = Some(at);
                self.timed = Some((self.bpm, self.beat_ms()));
                out.push(Drive::Freeze(Some(1.0)));
            }
            BuskPress::GrooveBeats(beats) => self.groove_beats = beats.max(0.25),
            BuskPress::Groove { down: false, .. } => {
                if self.groove.take().is_some() {
                    out.push(Drive::Freeze(None));
                }
            }
            BuskPress::EndingDown { swell, final_hit, at } => {
                let chained = self.ending_tail.is_some_and(|end| at < end);
                if !chained {
                    // The one before is still going: over, for this one.
                    out.extend(self.look_after_ending());
                }
                if chained {
                    // Pressed again within the window: the end called off,
                    // a final hit, the swell going on.
                    self.ending_tail = None;
                    self.due
                        .retain(|(_, drive)| !matches!(drive, Drive::BuildEnd { .. } | Drive::Hold { .. }));
                    if let Some(ending) = &mut self.ending {
                        ending.since = at;
                        ending.chained = true;
                    }
                    out.extend(self.final_hit(final_hit, at));
                } else if self.ending.is_some() {
                    out.extend(self.final_hit(final_hit, at));
                } else {
                    if let Some(item) = &swell {
                        // From nothing, which is what starts it.
                        out.extend([0.0, SWELL_START].map(|strength| Drive::Build {
                            item: item.clone(),
                            strength,
                        }));
                    }
                    self.ending = Some(EndingHeld {
                        since: at,
                        swell,
                        strength: SWELL_START,
                        chained: false,
                    });
                }
            }
            BuskPress::EndingUp { final_hit, at } => {
                if self.ending.is_none() {
                    return out;
                }
                // What's pending lands with the ending let go; its look
                // plays when the walk-in after it is let go.
                let pending = std::mem::take(&mut self.pending);
                self.pending_at = None;
                let held = self.hold;
                // One tapped before and still going is over already
                // (`EndingDown`): what lands calls off nothing of this one.
                out.extend(
                    self.land(pending, false)
                        .into_iter()
                        .filter(|drive| !matches!(drive, Drive::Look { .. } | Drive::Release | Drive::HoldOff { .. })),
                );
                // A black out on is on till the ending's own.
                self.hold = held;
                let Some(ending) = &self.ending else { return out };
                let beat = self.beat_ms();
                let times = self.ending_times;
                if at - ending.since < ENDING_TAP_MS && !ending.chained {
                    // A tap: the end now, its own final hit.
                    let ending = self.ending.take().expect("held");
                    if let Some(item) = ending.swell {
                        out.push(Drive::BuildEnd { item });
                    }
                    let dark = at + times.hit * beat;
                    if let Some(tagged) = final_hit {
                        self.hits.played(tagged.item.clone(), at, std::slice::from_ref(&tagged));
                        out.push(hit(&tagged.item, true));
                        self.schedule(dark, hit(&tagged.item, false));
                    }
                    self.schedule(
                        dark,
                        Drive::Hold {
                            hold: Hold::BlackOut,
                            fade: 0.0,
                        },
                    );
                    self.schedule(
                        dark + times.dark * beat,
                        Drive::Hold {
                            hold: Hold::WalkIn,
                            fade: (times.fade * beat / 1000.0) as f32,
                        },
                    );
                } else {
                    // Let go after a hold: the end, unless pressed again.
                    let end = at + ENDING_CHAIN_MS;
                    self.ending_tail = Some(end);
                    if let Some(item) = ending.swell.clone() {
                        self.schedule(end, Drive::BuildEnd { item });
                    }
                    self.schedule(
                        end,
                        Drive::Hold {
                            hold: Hold::BlackOut,
                            fade: 0.0,
                        },
                    );
                    self.schedule(
                        end + times.dark * beat,
                        Drive::Hold {
                            hold: Hold::WalkIn,
                            fade: (times.fade * beat / 1000.0) as f32,
                        },
                    );
                }
            }
            BuskPress::Swell(strength) => {
                if let Some(ending) = &mut self.ending {
                    ending.strength = strength.clamp(0.0, 1.0);
                    if let Some(item) = &ending.swell {
                        out.push(Drive::Build {
                            item: item.clone(),
                            strength: ending.strength,
                        });
                    }
                }
            }
            BuskPress::ColourOnHit => self.colour_on_hit = !self.colour_on_hit,
            BuskPress::Time(scale) => {
                let next = if self.time == scale { TimeScale::Normal } else { scale };
                let by = next.factor() / self.time.factor();
                self.time = next;
                out.push(Drive::Speed(by));
            }
            BuskPress::Tap(at) => self.tap(at),
            BuskPress::Downbeat(at) => self.beat = Some(at),
            BuskPress::Meter(beats) => self.beats_a_bar = beats.max(1.0),
            BuskPress::Double => self.bpm = (self.bpm * 2.0).min(FASTEST_BPM),
            BuskPress::Half => self.bpm = (self.bpm / 2.0).max(SLOWEST_BPM),
            BuskPress::Section(by) => self.section += by,
        }
        out
    }

    /// A build or a STOP GROOVE running as the tempo changes goes on from
    /// where it is, at the new tempo.
    fn keep_time(&mut self, now: f64) {
        let building = self.build.as_ref().is_some_and(Build::running);
        if !building && self.groove.is_none() {
            return;
        }
        let tempo = (self.bpm, self.beat_ms());
        let Some(was) = self.timed.replace(tempo).filter(|was| *was != tempo) else {
            return;
        };
        if let Some(build) = self.build.as_mut().filter(|build| build.running()) {
            build.started = now - (now - build.started) * was.0 / tempo.0;
        }
        if let Some(since) = &mut self.groove {
            *since = now - (now - *since) * tempo.1 / was.1;
        }
    }

    /// What runs on time, at `now`: a build's strength over its length
    /// (its end at full), STOP GROOVE ringing down, the ending's steps due,
    /// a colour waiting for its downbeat.
    pub fn tick(&mut self, now: f64) -> Vec<Drive> {
        let mut out = Vec::new();
        self.keep_time(now);
        if let Some(build) = &mut self.build
            && build.running()
        {
            let strength = build.strength_at(now, self.bpm);
            if (strength - build.strength).abs() >= 0.01 || strength >= 1.0 {
                build.strength = strength;
                out.push(Drive::Build {
                    item: build.item.clone(),
                    strength,
                });
            }
            if strength >= 1.0 {
                out.extend(self.end_build(true));
            }
        }
        if let Some(since) = self.groove {
            out.push(Drive::Freeze(Some(self.groove_level(now - since))));
        }
        while self.due.first().is_some_and(|(at, _)| *at <= now) {
            let (_, drive) = self.due.remove(0);
            if let Drive::Hold { hold, .. } = drive {
                self.hold_pressed = false;
                // One hold at a time: the one before let go first.
                if let Some(was) = self.hold.replace(hold).filter(|was| *was != hold) {
                    out.push(Drive::HoldOff { hold: was });
                }
                if hold == Hold::WalkIn {
                    // The ending's done.
                    self.ending = None;
                    self.ending_tail = None;
                }
            }
            out.push(drive);
        }
        if self.pending_at.is_some_and(|at| at <= now) {
            out.extend(self.go_now());
        }
        out
    }

    /// STOP GROOVE's level `held` milliseconds after it was pressed.
    #[must_use]
    pub fn groove_level(&self, held: f64) -> f32 {
        let beats = held.max(0.0) / self.beat_ms();
        GROOVE_SUSTAIN + (1.0 - GROOVE_SUSTAIN) * (-beats / self.groove_beats).exp() as f32
    }

    /// A beat, milliseconds: at the tapped tempo, else
    /// [`UNTAPPED_BPM`].
    #[must_use]
    pub fn beat_ms(&self) -> f64 {
        60_000.0 / if self.beat.is_some() { self.bpm } else { UNTAPPED_BPM }
    }

    /// The first downbeat after `now` (bars counted from the last tap);
    /// none: no tempo tapped.
    #[must_use]
    pub fn next_downbeat(&self, now: f64) -> Option<f64> {
        let origin = self.beat?;
        let bar = self.beat_ms() * self.beats_a_bar;
        let bars = ((now - origin) / bar).floor() + 1.0;
        Some(origin + bars * bar)
    }

    /// The ending going on (held, or let go and not yet ended): HIT plays
    /// the final hits.
    #[must_use]
    pub fn ending_on(&self) -> bool {
        self.ending.is_some()
    }

    /// A person's state press while AUTO plays: what it changes is theirs
    /// until Follow plan.
    fn took(&mut self, change: &Change) {
        if !self.auto {
            return;
        }
        match change {
            Change::Look(_) | Change::Back => self.taken.look = true,
            Change::Energy(_) => self.taken.energy = true,
            Change::Focus(_) | Change::Leads(_) => self.taken.focus = true,
            Change::Preset(_) | Change::NextColour | Change::Desk(_) => {}
        }
    }

    /// `drive` at `at`, in time order.
    pub(crate) fn schedule(&mut self, at: f64, drive: Drive) {
        let place = self.due.iter().position(|(when, _)| *when > at).unwrap_or(self.due.len());
        self.due.insert(place, (at, drive));
    }

    /// A final hit, fired: down now, let go a beat on.
    fn final_hit(&mut self, final_hit: Option<Tagged>, at: f64) -> Vec<Drive> {
        let Some(tagged) = final_hit else { return Vec::new() };
        self.hits.played(tagged.item.clone(), at, std::slice::from_ref(&tagged));
        let up = at + self.beat_ms();
        self.schedule(up, hit(&tagged.item, false));
        vec![hit(&tagged.item, true)]
    }

    /// The transport started (Play, a followed start, a setlist's): the
    /// engine lets go of a freeze then (`let_freeze_go_on_play`), so STOP
    /// and STOP GROOVE are let go of here too. The Console shows them
    /// released, STOP GROOVE's ring stops freezing the stage again, and
    /// STOP's settle still queued is called off. What's left to drive: the
    /// stop effect's end, and the freeze let go (already gone in the engine:
    /// sent so a busk on another engine agrees). Nothing when neither is
    /// held.
    pub fn transport_started(&mut self) -> Vec<Drive> {
        let mut out = self.look_after_ending();
        out.extend(self.let_stop_go());
        if self.groove.take().is_some() && !out.contains(&Drive::Freeze(None)) {
            out.push(Drive::Freeze(None));
        }
        out
    }

    /// Whether STOP or STOP GROOVE is held (a freeze laid or due).
    #[must_use]
    pub fn freezing(&self) -> bool {
        self.stop.is_some() || self.groove.is_some()
    }

    /// Whether an ending let go is still to black the stage out or bring the
    /// walk-in up.
    #[must_use]
    pub fn ending_due(&self) -> bool {
        self.due.iter().any(|(_, drive)| matches!(drive, Drive::Hold { .. }))
    }

    /// An ending let go and still going ([`ending_due`](Self::ending_due))
    /// called off: nothing of it comes any more, its swell ends, and the black
    /// out it laid is let go. One still held under a finger goes on.
    fn call_off_ending(&mut self) -> Vec<Drive> {
        if !self.ending_due() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let dark = self
            .due
            .iter()
            .any(|(_, drive)| matches!(drive, Drive::Hold { hold: Hold::BlackOut, .. }));
        self.due.retain(|(_, drive)| match drive {
            Drive::Hold { .. } => false,
            Drive::BuildEnd { .. } => {
                out.push(drive.clone());
                false
            }
            _ => true,
        });
        self.ending = None;
        self.ending_tail = None;
        if !dark && self.hold == Some(Hold::BlackOut) {
            self.hold = None;
            out.push(Drive::HoldOff { hold: Hold::BlackOut });
        }
        out
    }

    /// [`call_off_ending`](Self::call_off_ending), and the look back up where
    /// it was dark already.
    fn look_after_ending(&mut self) -> Vec<Drive> {
        let mut out = self.call_off_ending();
        if out.contains(&Drive::HoldOff { hold: Hold::BlackOut }) {
            out.extend(self.back(false));
        }
        out
    }

    /// Everything of the moment let go, and nothing left to happen on time: an
    /// ending called off would black the stage out seconds after.
    fn let_go(&mut self) -> Vec<Drive> {
        let mut out = self.transport_started();
        out.extend(self.hit.take().map(|item| hit(&item, false)));
        out.extend(self.fill.take().map(|item| Drive::Fill { item, down: false }));
        out.extend(self.build.take().map(|build| Drive::BuildEnd { item: build.item }));
        let swell = self.ending.take().and_then(|ending| ending.swell);
        out.extend(swell.map(|item| Drive::BuildEnd { item }));
        self.ending_tail = None;
        for (_, drive) in std::mem::take(&mut self.due) {
            if matches!(drive, Drive::Hit { down: false, .. }) && !out.contains(&drive) {
                out.push(drive);
            }
        }
        out
    }

    /// STOP let go: its effect's end and the settle called off, the stage
    /// as the look has it.
    fn let_stop_go(&mut self) -> Vec<Drive> {
        let Some(item) = self.stop.take() else { return Vec::new() };
        let mut out = Vec::new();
        let pending = self.due.iter().any(|(_, drive)| *drive == hit(&item, false));
        self.due
            .retain(|(_, drive)| *drive != hit(&item, false) && *drive != Drive::Freeze(Some(STOP_LOW)));
        if pending {
            out.push(hit(&item, false));
        }
        out.push(Drive::Freeze(None));
        out
    }

    fn next_colour(&mut self) -> Vec<Drive> {
        self.colour_waiting = false;
        self.colour += 1;
        vec![Drive::Colour {
            preset: self.preset,
            colour: self.colour,
        }]
    }

    /// Back to the look: the saved look at the energy and focus now, or
    /// (`release`, with no look) every column given back. Under a hold or
    /// a stop: nothing, it plays when they're let go.
    fn back(&self, release: bool) -> Vec<Drive> {
        if self.hold.is_some() {
            return Vec::new();
        }
        match &self.look {
            Some(look) => vec![Drive::Look {
                look: look.clone(),
                energy: self.energy,
                focus: self.focus,
                fade: self.fade_seconds(),
            }],
            None if release => vec![Drive::Release],
            None => Vec::new(),
        }
    }

    /// What's pending landed, else the look played again (as a fill or a
    /// build covered it).
    fn go_to_queued(&mut self) -> Vec<Drive> {
        // Under a hold it goes on waiting: landing it would take a black out
        // off with nobody's hand on it.
        if self.hold.is_some() {
            return Vec::new();
        }
        let pending = std::mem::take(&mut self.pending);
        self.pending_at = None;
        let mut out = self.land(pending, false);
        if !out.iter().any(|drive| matches!(drive, Drive::Look { .. })) {
            out.extend(self.back(false));
        }
        out
    }

    /// Everything pending, landed now.
    fn go_now(&mut self) -> Vec<Drive> {
        let pending = std::mem::take(&mut self.pending);
        self.pending_at = None;
        self.land(pending, true)
    }

    /// `changes` made: the controls set, then what they ask, in order:
    /// the look (once, at the energy and focus they leave), the preset and
    /// its colours, the desk's presses. `release`: a look let go gives
    /// every column back.
    fn land(&mut self, changes: Pending, release: bool) -> Vec<Drive> {
        let mut out = Vec::new();
        let before = self.committed();
        let look_changed = changes.look.is_some() || changes.back;
        let mut changes = changes;
        if changes.back
            && let Some(back) = self.history.pop()
        {
            changes.look = Some(back.look);
            changes.energy = Some(back.energy);
            changes.focus = Some(back.focus);
            changes.leads = Some(back.leads);
            if back.preset != self.preset || back.colour != self.colour {
                self.preset = back.preset;
                self.colour = back.colour;
                out.push(Drive::Colour {
                    preset: back.preset,
                    colour: back.colour,
                });
            }
        }
        if let Some(look) = changes.look {
            self.look = look;
            // A look lets a hold go: its columns given back first. An
            // ending still to come would black it out seconds after.
            if self.look.is_some() {
                out.extend(self.call_off_ending());
                out.extend(self.hold.take().map(|hold| Drive::HoldOff { hold }));
            }
        }
        if let Some(energy) = changes.energy {
            self.energy = energy.clamp(0.0, 1.0);
        }
        if let Some(focus) = changes.focus {
            self.focus = focus.clamp(0.0, 1.0);
        }
        if let Some(leads) = changes.leads
            && leads != self.leads
        {
            self.leads = leads;
            out.push(Drive::Leads(self.leads.clone()));
        }
        let moved = (self.look.clone(), self.energy, self.focus) != (before.look.clone(), before.energy, before.focus);
        if moved || look_changed {
            out.extend(self.back(release && look_changed));
        }
        if let Some(preset) = changes.preset {
            self.preset = preset;
            self.colour = 0;
            out.push(Drive::Colour { preset, colour: 0 });
        }
        for _ in 0..changes.next_colours {
            if self.colour_on_hit {
                self.colour_waiting = true;
            } else {
                out.extend(self.next_colour());
            }
        }
        if !changes.desk.is_empty() {
            out.push(Drive::Desk(changes.desk));
        }
        // What was committed before is where BACK goes (BACK itself goes
        // back through the history, so it isn't kept).
        if !changes.back && self.committed() != before {
            self.history.push(before);
            if self.history.len() > HISTORY {
                self.history.remove(0);
            }
        }
        out
    }

    /// The state committed now.
    #[must_use]
    pub fn committed(&self) -> Committed {
        Committed {
            look: self.look.clone(),
            energy: self.energy,
            focus: self.focus,
            preset: self.preset,
            colour: self.colour,
            leads: self.leads.clone(),
        }
    }

    /// The crossfade, seconds.
    #[must_use]
    pub fn fade_seconds(&self) -> f32 {
        match self.crossfade {
            Crossfade::Snap => 0.0,
            Crossfade::Seconds(seconds) => seconds,
            Crossfade::Beats(beats) => (f64::from(beats) * self.beat_ms() / 1000.0) as f32,
        }
    }

    /// The build stopped; `then` the look at the queued energy.
    fn end_build(&mut self, then: bool) -> Vec<Drive> {
        let Some(build) = self.build.take() else { return Vec::new() };
        let mut out = vec![Drive::BuildEnd { item: build.item }];
        // AUTO's own ends in the look: what a person queued waits for GO.
        if std::mem::take(&mut self.auto_build) {
            out.extend(then.then(|| self.back(false)).into_iter().flatten());
        } else if then {
            out.extend(self.go_to_queued());
        }
        out
    }

    /// A tap at `at`: the tempo the taps since the last pause make, from
    /// the second on; the beat falls on it.
    fn tap(&mut self, at: f64) {
        if self.taps.last().is_some_and(|last| at - last > TAP_GAP_MS || at <= *last) {
            self.taps.clear();
        }
        self.taps.push(at);
        if self.taps.len() > TAPS_KEPT {
            self.taps.remove(0);
        }
        if let (Some(first), Some(last)) = (self.taps.first(), self.taps.last())
            && self.taps.len() >= 2
        {
            let beat = (last - first) / (self.taps.len() - 1) as f64;
            self.bpm = (60_000.0 / beat).clamp(SLOWEST_BPM, FASTEST_BPM);
            self.beat = Some(at);
        }
    }
}
