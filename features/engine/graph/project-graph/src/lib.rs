//! The graph a project plays through, as a [`graph::Description`]: a pure
//! function of the project, so the engine's assembly only makes what it
//! names and applies the [`graph::Changes`] from one to the next.
//!
//! ```text
//! transport ──timeline──▶ metronome ─────────────────────────────────────────▶ outlet
//!           ──timeline──▶ player (per track, per kind it holds), and its MIDI or audio input (when monitored)
//!                           ├─audio──▶ effects ──▶ fader ──▶ its folder's entry, or the master
//!                           ├─midi───▶ the track's MIDI outlet (──▶ its MIDI output, when it has one)
//!                           │          and its first instrument, else its click (when it holds the click),
//!                           │          and through its MIDI sends to theirs
//!                           ├─dmx────▶ the lighting outlet (one, every track merged)
//!                           └─video──▶ the track's video outlet
//! master's effects ──▶ master ──▶ outlet, and its meter
//! every fader ──▶ its track's meter
//! a track's tap (pre-FX, pre-fader, post-fader) ──▶ send ──▶ a track's entry, an effect's key, or the outlet
//! ```
//!
//! - **A track** has a [`Role::Player`] for each kind of item it holds that
//!   the engine plays, into its effect chain ([`Role::Effect`], in chain
//!   order: every loaded one the engine puts in the graph, bypassed ones
//!   included), into its [`Role::Fader`]. A track holding nothing of a kind
//!   has no player for it.
//! - **An effect takes sound, MIDI or both** ([`Takes`]). One that takes
//!   sound hears what came before it in the chain. An instrument (MIDI, no
//!   sound in) heads what follows it: the effects after it take its sound
//!   and what came before it, summed. A track's MIDI goes into the first
//!   effect that takes MIDI.
//! - **A track's MIDI effects** ([`Takes::Notes`]) come first, in chain
//!   order and wherever they sit in it: what its players, its live input and
//!   its received MIDI sends play goes through them, and what they put out
//!   is the track's MIDI (its instrument's, its outlet's, its sends').
//! - **A track's MIDI input** ([`Role::MidiInput`]), while the track's
//!   input is MIDI and it's monitored: the transport's timeline in, its
//!   MIDI out routed as a player's MIDI is. What it hears (which device,
//!   which channel, armed or not) is the engine's to decide.
//! - **A track's audio input** ([`Role::Input`]), while the track is
//!   armed, its input is audio and it's monitored: the transport's
//!   timeline in, its sound into the track's chain as a player's is, so
//!   it's heard through the track's effects and fader. When it's heard
//!   (on, or on auto while recording or stopped) is the engine's to decide.
//! - **A track's MIDI output** ([`Role::MidiOutput`]), when its strip
//!   names one (`mixer::Strip::midi_output`) and it has MIDI: its MIDI
//!   outlet into it. Which port that is, the engine decides.
//! - **The clock out** ([`Role::ClockOut`]) leads MIDI clock and timecode
//!   from the transport's timeline. Whether there is one is the computer's
//!   setting, not the project's, so the engine adds it to what this
//!   describes.
//! - **A player's outputs are routed by their media** ([`Destination`]):
//!   a kind declares its outputs (`item::KindPlayer::outputs`), and this
//!   is the one place that says where each media goes. A port the graph
//!   can't carry there is refused when the graph is built, as a value
//!   (`graph::Description::check`, [`processor::ConnectError`]).
//! - **Where a fader goes** is `mixer`'s rule and the old engine's `share`:
//!   while its parent send is on, into its folder's **entry** (the first of
//!   the folder's effects, else its fader) or, at the top, the master's
//!   entry; nowhere while it's off. While something is soloed, a track that
//!   only feeds a soloed bus (`Pass::Feed`) goes nowhere and a soloed
//!   track with no way out (`Pass::Monitor`) goes straight to the master.
//! - **A track's MIDI** is what its players make and what its effects put
//!   out on their `midi` output (a drum trigger's notes, [`Makes::midi_out`]).
//!   It goes to the track's MIDI outlet, and **through each MIDI send**
//!   (`routing::Send::midi`, not muted, to a track) to the receiving
//!   track's first instrument (else its click) and its MIDI outlet. A
//!   send carries every channel as it is (its channel mapping isn't played
//!   yet).
//! - **A send's sound** ([`Role::Send`], a fader at the send's level and
//!   pan) taps its track where the send says (pre-FX, pre-fader or
//!   post-fader, as the old engine did) and goes into the destination
//!   track's entry, summed with whatever else arrives there (a bus is a
//!   track that sums its sends); into channels 3 and up, to the first of
//!   the destination's effects with a `key` input (a gate's sidechain); a
//!   hardware send, to the outlet. The graph's latency compensation lines
//!   a sent copy up with the direct path wherever they meet. A send's
//!   mono switch isn't played. Stereo pairs beyond the first can be
//!   tapped pre-fader on a sampler or wide chain.
//! - **Item inserts**: hosts that partition audio schedules with [`ItemPlayers`]
//!   route each processed clip through its own chain before the track trim.
//!   The graph aligns it with dry clips and lets its tail overlap later clips.
//! - **Not yet** (each is a missing processor, not a missing rule): a
//!   send's MIDI channel mapping, a track's audio input and the monitoring
//!   chain (heard while recording or monitoring, never rendered), a track's
//!   MIDI muted with its fader, an effect's MIDI into the instruments after
//!   it on its own track.
//!
//! Moved from `apps/studio/engine-assembly` (`Mix::follow`, `route` and `strip`),
//! where it was spread over the code that made the processors.

use audio::Audio;
use dmx::Dmx;
pub mod effects;
pub use house::leak;
mod house;
mod item_players;
pub use item_players::ItemPlayers;

use effect_chains::Owner as Chain;
use signal::Block;

pub use effects::Effect;
use graph::Description;
use midi::Midi;
use mixer::Pass;
use processor::{Kind, Port};
use project::ProjectState;
use routing::{Send, SendId, Tap};
use track::TrackId;
use video::Video;

/// A phase may occur more than once. Its final insert is unique in the song.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PhaseRun {
    pub last: u64,
    pub phase: signal::Phase,
}

impl PhaseRun {
    /// The static controls and the lanes played in their place. Both
    /// desktop and browser use their ordinary strip automation reader.
    pub fn settings(
        self,
        project: &ProjectState,
        played: fn(&ProjectState, &automation::Envelope) -> Vec<curve::Point>,
    ) -> Option<(bool, f32, [Vec<curve::Point>; 2])> {
        use parameters::{Address, Holder, ParameterId};
        let (owner, _, _) = project.effects.block(self.last)?;
        let chain = project.effects.chain(owner)?;
        let layer = effects::plain(chain)?;
        let db = layer
            .trims
            .iter()
            .find(|trim| trim.phase == self.phase)
            .map_or(0., |trim| trim.gain_db);
        let on = !chain.bypass && !layer.bypass_phases.contains(&self.phase);
        let holder = match owner {
            Chain::Track(id) => Holder::Track(id.0),
            Chain::Master => Holder::Master,
            // Nothing plays its envelopes: on and by how much is what it's set to.
            Chain::Mastering => return Some((on, db, Default::default())),
            Chain::Input(_) | Chain::Item(_) | Chain::Monitoring => return None,
        };
        let lanes = if chain.bypass {
            Default::default()
        } else {
            ["on", "makeup"].map(|key| {
                let address = Address::new(holder, ParameterId::name(format!("phase.{}.{key}", self.phase.slug())));
                project
                    .automation
                    .on(&address)
                    .filter(|env| project.plays(env))
                    .map(|env| played(project, env))
                    .unwrap_or_default()
            })
        };
        Some((on, db, lanes))
    }
}

/// What a node is for: the assembly makes each one's processor from this.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    /// The transport: its `timeline` drives every player and the metronome.
    Transport,
    Metronome,
    /// The master's fader, into the outlet.
    Master,
    /// What the device plays: the graph's audio outlet.
    Outlet,
    /// A latency-aligned physical destination beside the monitor pair.
    /// Separate master assignments may overlap or have different gains.
    Hardware {
        start: u32,
        count: u32,
        gain_bits: u32,
        assignment: usize,
    },
    /// A track's fader (volume, pan, mute).
    Fader(TrackId),
    /// A track's pre-FX volume and pan, before its effects: there only
    /// while a pre-FX envelope plays (`ProjectState::pre_fx_automated`).
    PreFx(TrackId),
    /// A track's input trim: what the track plays and hears, before its
    /// chain. There only while its trim isn't 0 dB, so a track at unity
    /// costs nothing.
    Trim(TrackId),
    /// The player for one kind of item on one track.
    Player {
        track: TrackId,
        kind: &'static str,
    },
    /// A track's MIDI input, while it's monitored: MIDI from a device,
    /// placed on the timeline; routed as a player's MIDI is.
    MidiInput(TrackId),
    /// A track's audio input from the sound card, while it's armed and
    /// monitored: into its chain as a player's sound is.
    Input(TrackId),
    /// A track's MIDI to the port its strip names: fed by its MIDI outlet.
    MidiOutput(TrackId),
    /// What leads MIDI clock and timecode to the MIDI outputs, from the
    /// transport's timeline. Never described here: the engine adds it.
    ClockOut,
    /// An effect: a block of a plain chain, or a whole chain ([`effects`]).
    Effect(Effect),
    /// Mix one run of a phase against its aligned input, after this slot.
    Phase(PhaseRun),
    /// Where the mastering section comes back to the mix while it's played
    /// ([`place_mastering`]): `in` the mastered mix, `dry` the mix.
    Mastered,
    /// A track's MIDI as it leaves the track: what its players make,
    /// merged. What a MIDI output (or a test) reads.
    MidiOutlet(TrackId),
    /// The click's sound, on a track that holds the click as MIDI
    /// (`midi_conventions::Role::Click`) and no instrument that takes it:
    /// the one instrument the engine has built in until a track can hold
    /// one. Its sound goes where the track's players' does.
    Click(TrackId),
    /// Every track's DMX, merged: what a lighting output reads.
    LightingOutlet,
    /// A track's picture. A picture input takes one source, so it's one
    /// per track.
    VideoOutlet(TrackId),
    /// A send's sound: its level and pan applied to what it taps, into
    /// where it goes (a fader, as the old engine's send was: `mixer::Mix::of`).
    Send(SendId),
    /// A track's meter: what its fader puts out (`strip-meter`).
    Meter(TrackId),
    /// The master's meter: what the master's fader puts out.
    MasterMeter,
    /// A live tap: one point of a strip copied out while the song plays.
    /// Never described by [`describe`]: the engine opens and closes them
    /// and has [`place_taps`] put them in.
    LiveTap(TapPlace),
}

/// The strip a live tap is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TapStrip {
    Track(TrackId),
    Master,
}

/// Where in a strip a live tap hears (the `render` contract's `Tap`, the
/// ones the graph has: not inside a Signal instance).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TapAt {
    /// The track's own media alone: its players, its click, its input.
    Input,
    /// Everything into its effects: its media, its children's sum and
    /// what's sent to it.
    PreFx,
    /// Into the effect at `place` (from 1, as the chain is shown: an
    /// unloaded effect has its place and passes its sound on).
    FxIn(u32),
    /// Out of the effect at `place` (from 1, likewise).
    FxOut(u32),
    /// After its effects, before its fader.
    PostFx,
    /// What its fader puts out.
    PostFader,
}

/// One live tap's place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TapPlace {
    pub strip: TapStrip,
    pub at: TapAt,
}

/// Where a player output of each media goes. The one table of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destination {
    /// Into the track's effects, else its fader, as sound.
    Fader,
    /// To the track's MIDI outlet, and its first instrument (else its click).
    Midi,
    /// To the one lighting outlet.
    Lighting,
    /// To the track's video outlet.
    Video,
}

impl Destination {
    /// Where an output of media `kind` goes; `None` for media this engine
    /// has nowhere for (such an output is left unconnected, and the
    /// assembly's test refuses a kind that declares one).
    pub fn of(kind: Kind) -> Option<Destination> {
        if kind.is::<Audio>() {
            Some(Destination::Fader)
        } else if kind.is::<Midi>() {
            Some(Destination::Midi)
        } else if kind.is::<Dmx>() {
            Some(Destination::Lighting)
        } else if kind.is::<Video>() {
            Some(Destination::Video)
        } else {
            None
        }
    }
}

/// A kind of item the engine can play, and what its player produces.
#[derive(Debug, Clone, Copy)]
pub struct Plays {
    pub kind: &'static str,
    pub outputs: &'static [Port],
}

/// An instrument's input for live notes apart from its track's
/// (`plugin_audio::LIVE`; [`Makes::live_in`]).
const LIVE_PORT: &str = "live";

/// What an effect takes in, which says where it sits in a chain. Its
/// output is always sound, on `out`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Takes {
    /// Sound on `in`: an effect.
    Audio,
    /// MIDI on `midi`, no sound in: an instrument (`synth-engine`,
    /// `sampler-engine`). It heads what follows it in its chain.
    Midi,
    /// Sound on `in` and MIDI on `midi`: a signal chain (`signal-engine`).
    AudioAndMidi,
    /// An audio effect listening to a copy of MIDI for controller mappings.
    AudioWithMidiTap,
    /// MIDI on `midi` and MIDI out on `midi`, no sound: a MIDI effect. The
    /// track's MIDI goes through all of its chain's, in order, on its way
    /// to anything that hears it.
    Notes,
}

impl Takes {
    pub const fn audio(self) -> bool {
        matches!(self, Takes::Audio | Takes::AudioAndMidi | Takes::AudioWithMidiTap)
    }

    pub const fn midi(self) -> bool {
        matches!(self, Takes::Midi | Takes::AudioAndMidi | Takes::AudioWithMidiTap)
    }
}

/// What the engine can make, beside the roles it always has.
pub struct Makes<'a> {
    /// The kinds of item that have a player, in the order they're made.
    pub players: &'a [Plays],
    /// What an effect node's block takes in ([`effects::Run::block`]), or
    /// `None` to leave it out of the graph (it's passed by). An engine that
    /// can't find an effect still puts a node there (one that passes its
    /// sound through, shown as unavailable), so it says [`Takes::Audio`]
    /// rather than `None`.
    pub effect: &'a dyn Fn(&Block) -> Option<Takes>,
    /// Whether an effect puts out MIDI on a `midi` output (a drum
    /// trigger): it's part of its track's MIDI.
    pub midi_out: &'a dyn Fn(&Block) -> bool,
    /// Whether an effect has a `key` input (a gate's sidechain): a send
    /// into its track's channels 3 and up goes there.
    pub key_in: &'a dyn Fn(&Block) -> bool,
    /// Whether an instrument takes live notes on a `live` input of their
    /// own (a hosted CLAP: it marks them live): the track's live MIDI input
    /// goes there instead of `midi`.
    pub live_in: &'a dyn Fn(&Block) -> bool,
}

impl<'a> Makes<'a> {
    /// No effects: every one passed by.
    pub const fn players(players: &'a [Plays]) -> Makes<'a> {
        Makes {
            players,
            effect: &|_| None,
            midi_out: &|_| false,
            key_in: &|_| false,
            live_in: &|_| false,
        }
    }
}

/// The MIDI effects of `chain`, in order. Bypassed ones are here: a bypass is
/// their slot's to play.
fn notes_in_graph<'s>(project: &'s ProjectState, makes: &Makes<'_>, chain: Chain) -> Vec<Placed<'s>> {
    let mut placed = placed(project, makes, chain);
    placed.retain(|placed| placed.takes == Takes::Notes);
    placed
}

/// An effect node in the graph: which, what it runs, and what it takes in.
struct Placed<'s> {
    id: Effect,
    block: std::borrow::Cow<'s, Block>,
    takes: Takes,
}

/// A chain's effects as the graph holds them ([`effects::of`]): the nodes
/// the engine puts in the graph, in chain order, with what each takes in.
/// A bypassed effect stays in the graph (its node fades to its dry sound,
/// so bypassing never clicks and never changes the chain's latency); an
/// unloaded one is left out. The MIDI effects aren't among them
/// ([`notes_in_graph`]): no sound goes through them.
fn in_graph<'s>(project: &'s ProjectState, makes: &Makes<'_>, chain: Chain) -> Vec<Placed<'s>> {
    let mut placed = placed(project, makes, chain);
    placed.retain(|placed| placed.takes != Takes::Notes);
    placed
}

fn placed<'s>(project: &'s ProjectState, makes: &Makes<'_>, chain: Chain) -> Vec<Placed<'s>> {
    let Some(of) = project.effects.chain(chain) else {
        return Vec::new();
    };
    effects::of(of, chain)
        .into_iter()
        .filter_map(|(id, run)| {
            (makes.effect)(&run.block).map(|takes| Placed {
                id,
                block: run.block,
                takes,
            })
        })
        .collect()
}

/// How many pairs past its first `chain` carries: a plain chain wider than
/// a pair (REAPER's track channels) runs each of its effects that takes
/// sound over all its channels (the engine's wide slot), its channels 3
/// and up on lanes from effect to effect. None for any other.
pub fn lanes_of(project: &ProjectState, chain: Chain) -> usize {
    lanes_for(width_of(project, chain))
}

/// How many channels `chain`'s effects run over: a pair, or for a plain
/// chain wider than one, its own, and as many more as what is sent to its
/// track lands on (a second key picked in the window takes the next free
/// pair, as REAPER widens a track a send is drawn onto).
pub fn width_of(project: &ProjectState, chain: Chain) -> u16 {
    let wide = project
        .effects
        .chain(chain)
        .filter(|of| of.inputs > 2 && effects::plain(of).is_some());
    let Some(of) = wide else { return 2 };
    let sent = |send: &Send| match (chain, send.to) {
        (Chain::Track(id), routing::Destination::Track { track, channels }) if id == track && send.audio.is_some() => {
            channels.start.saturating_add(channels.count).next_multiple_of(2)
        }
        _ => 0,
    };
    let reached = project.routing.sends().iter().map(sent).max().unwrap_or(0);
    let most = 2 * (MOST_LANES as u16 + 1);
    of.inputs.max(u16::try_from(reached).unwrap_or(most)).min(most.max(of.inputs))
}

/// The most pairs a wide chain carries past its first: 64 channels.
pub const MOST_LANES: usize = 31;

/// The names of a wide chain's lanes ([`lanes_of`]), each an input and an
/// output of every effect that takes sound on it: `lane2` carries channels
/// 3 and 4, `lane3` 5 and 6, …
pub const LANES: [&str; MOST_LANES] = [
    "lane2", "lane3", "lane4", "lane5", "lane6", "lane7", "lane8", "lane9", "lane10", "lane11", "lane12", "lane13", "lane14", "lane15",
    "lane16", "lane17", "lane18", "lane19", "lane20", "lane21", "lane22", "lane23", "lane24", "lane25", "lane26", "lane27", "lane28",
    "lane29", "lane30", "lane31", "lane32",
];

/// Lane `k` (from 1: channels `2k + 1` and `2k + 2`).
#[must_use]
pub fn lane(k: usize) -> Option<&'static str> {
    k.checked_sub(1).and_then(|at| LANES.get(at)).copied()
}

/// How many pairs past its first a chain of `width` channels carries.
#[must_use]
pub fn lanes_for(width: u16) -> usize {
    usize::from(width).div_ceil(2).saturating_sub(1).min(MOST_LANES)
}

/// Where sound coming into a chain goes: its first effect that takes
/// sound, else `then`. An instrument before it adds its sound there too.
/// Put each of `taps` in `description` (made by [`describe`] for
/// `project` on an engine that `makes` these): a [`Role::LiveTap`] node
/// hearing its place, by edges off the strip's nodes that are there. A
/// tap at an effect the chain hasn't is put in hearing nothing. Adding or
/// removing one changes no other node or connection.
pub fn place_taps(
    description: &mut Description<Role>,
    project: &ProjectState,
    makes: &Makes<'_>,
    taps: impl IntoIterator<Item = TapPlace>,
) {
    for place in taps {
        let node = Role::LiveTap(place);
        description.node_ordered(node);
        let (fader, chain) = match place.strip {
            TapStrip::Track(track) => (Role::Fader(track), Chain::Track(track)),
            TapStrip::Master => (Role::Master, Chain::Master),
        };
        let effects = in_graph(project, makes, chain);
        // Places are counted as the chain is shown, unloaded effects too.
        let places = project
            .effects
            .chain(chain)
            .map(|of| effects::places(of, chain))
            .unwrap_or_default();
        let there = |at: u32| usize::try_from(at).ok().filter(|at| (1..=places.len()).contains(at));
        let running = |id: &Option<Effect>| id.filter(|id| effects.iter().any(|placed| placed.id == *id)).map(Role::Effect);
        // What goes into `to`'s sound, as described.
        let into = |description: &Description<Role>, to: Role| -> Vec<(Role, &'static str)> {
            description
                .connections()
                .iter()
                .filter(|c| c.to == to && c.input == "in")
                .map(|c| (c.from, c.output))
                .collect()
        };
        // Where the strip's own sound goes in: its trim, else its pre-FX
        // node, else its chain.
        let head = match place.strip {
            TapStrip::Track(track) => trimmed(project, track)
                .or_else(|| project.pre_fx_automated(track).then_some(Role::PreFx(track)))
                .unwrap_or_else(|| entry(&effects, fader)),
            TapStrip::Master => entry(&effects, fader),
        };
        let own = |from: &Role| match (place.strip, from) {
            (TapStrip::Track(track), Role::Player { track: of, .. } | Role::Click(of) | Role::Input(of)) => *of == track,
            (TapStrip::Track(track), Role::Effect(id)) => effects::find(&project.effects, *id)
                .is_some_and(|run| matches!(run.owner,Chain::Item(item) if project.items.get(item).is_some_and(|i|i.track==track))),
            (TapStrip::Track(track), Role::Phase(run)) => {
                matches!(project.effects.block(run.last),Some((Chain::Item(id),_,_)) if project.items.get(id).is_some_and(|i|i.track==track))
            }
            _ => false,
        };
        let heard: Vec<(Role, &'static str)> = match place.at {
            TapAt::PostFader => vec![(fader, "out")],
            TapAt::PostFx => into(description, fader),
            // An unloaded effect passes its sound on: out of it is what comes
            // out of the one before, into it what goes into the one after.
            TapAt::FxOut(at) => there(at).map_or_else(Vec::new, |at| match places[..at].iter().rev().find_map(running) {
                Some(effect) => vec![(effect, "out")],
                None => into(description, entry(&effects, fader)),
            }),
            TapAt::FxIn(at) => there(at).map_or_else(Vec::new, |at| {
                into(description, places[at - 1..].iter().find_map(running).unwrap_or(fader))
            }),
            TapAt::PreFx => into(description, entry(&effects, fader)),
            TapAt::Input => into(description, head).into_iter().filter(|(from, _)| own(from)).collect(),
        };
        for (from, output) in heard {
            description.connect_ordered(from, output, node, "in");
        }
    }
}

/// How a graph goes through the song's mastering section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mastering {
    /// At its own level: an export with mastering.
    Printed,
    /// Beside the mix, the one or the other heard at one loudness, through
    /// a [`Role::Mastered`]: playback.
    Compared,
}

/// Put `project`'s mastering section into `description` (as described for it
/// on an engine that `makes` these): after the master's fader, before
/// everything the mix goes out by. The master's meter stays on the mix. With
/// nothing in the section, or the mix going nowhere (the strips soloed heard
/// alone), nothing is changed.
pub fn place_mastering(description: &mut Description<Role>, project: &ProjectState, makes: &Makes<'_>, how: Mastering) {
    let effects = in_graph(project, makes, Chain::Mastering);
    let outputs: Vec<graph::Connection<Role>> = description
        .connections()
        .iter()
        .filter(|c| c.from == Role::Master && matches!(c.to, Role::Outlet | Role::Hardware { .. }))
        .cloned()
        .collect();
    let Some(head) = effects.iter().find(|placed| placed.takes.audio()).filter(|_| !outputs.is_empty()) else {
        return;
    };
    // The chain's last goes into the match; printed, what would go there
    // goes out instead.
    let mut dry = Vec::new();
    let mut section = Description::new();
    chain(&mut section, &effects, Role::Mastered, 0, &mut dry);
    for input in dry {
        // The phase that starts the section has the mix for its dry sound.
        let before: Vec<(Role, &'static str)> = section
            .connections()
            .iter()
            .filter(|c| c.to == input.first && c.input == "in" && !input.instruments.contains(&c.from))
            .map(|c| (c.from, c.output))
            .collect();
        if input.first == Role::Effect(head.id) {
            section.connect_ordered(Role::Master, "out", input.end, "dry");
        }
        for (from, output) in before {
            section.connect_ordered(from, output, input.end, "dry");
        }
    }
    *description = description.with(&graph::Changes {
        disconnect: outputs.clone(),
        connect: Vec::new(),
        add: Vec::new(),
        remove: Vec::new(),
    });
    for node in section.nodes().iter().filter(|node| **node != Role::Mastered) {
        description.node_ordered(*node);
    }
    description.connect_ordered(Role::Master, "out", Role::Effect(head.id), "in");
    let mut ends = Vec::new();
    for c in section.connections() {
        if c.to == Role::Mastered {
            ends.push((c.from, c.output));
        } else {
            description.connect_ordered(c.from, c.output, c.to, c.input);
        }
    }
    if how == Mastering::Compared {
        for (from, output) in ends.drain(..) {
            description.connect_ordered(from, output, Role::Mastered, "in");
        }
        description.connect_ordered(Role::Master, "out", Role::Mastered, "dry");
        ends.push((Role::Mastered, "out"));
    }
    for out in outputs {
        for (from, output) in &ends {
            description.connect_ordered(*from, output, out.to, out.input);
        }
    }
}

/// A track's trim, when it has one (its trim isn't 0 dB).
fn trimmed(project: &ProjectState, track: TrackId) -> Option<Role> {
    (project.mixer.strip(track).trim != 0.0).then_some(Role::Trim(track))
}

fn entry(effects: &[Placed<'_>], then: Role) -> Role {
    effects
        .iter()
        .find(|placed| placed.takes.audio())
        .map_or(then, |placed| Role::Effect(placed.id))
}

/// Whether a track's player of a kind that `plays` is told to play nothing,
/// because the track's fader is shut: the track is muted, or isn't part of
/// what's soloed ([`Pass::Off`]). Only for a kind that makes no sound of
/// its own (MIDI, DMX, video): its output doesn't go through the fader, so
/// its notes and cues stop here, as the old engine muted a track's MIDI with
/// it. A kind that makes sound is left playing: the fader silences it
/// without a click. A track at volume 0 isn't muted.
pub fn muted_with_its_fader(project: &ProjectState, track: TrackId, plays: &Plays) -> bool {
    let makes_sound = plays
        .outputs
        .iter()
        .any(|port| Destination::of(port.kind) == Some(Destination::Fader));
    !makes_sound && (project.mixer.strip(track).muted || project.solo_mix().pass(&project.tracks, &project.routing, track) == Pass::Off)
}

/// The nodes and connections every engine has, whatever the project: the
/// transport into the metronome, the metronome and the master into the
/// outlet.
pub fn fixed() -> Description<Role> {
    base(true)
}

fn base(main: bool) -> Description<Role> {
    let mut description = Description::new();
    description
        .node_ordered(Role::Transport)
        .node_ordered(Role::Metronome)
        .node_ordered(Role::Master)
        .node_ordered(Role::Outlet)
        .connect_ordered(Role::Transport, "timeline", Role::Metronome, "timeline")
        .connect_ordered(Role::Metronome, "out", Role::Outlet, "in");
    if main {
        description.connect_ordered(Role::Master, "out", Role::Outlet, "in");
    }
    description
        .connect_ordered(Role::Master, "out", Role::MasterMeter, "in")
        // The master's fader plays its automation at the transport's place,
        // and fades out and in round a locate while playing (the declick).
        .connect_ordered(Role::Transport, "timeline", Role::Master, "timeline")
        .connect_ordered(Role::Transport, "declick", Role::Master, "declick");
    description
}

/// The instruments played from sound packs: one pack (`sampler`), or a kit or
/// a keyboard of layered ones (`layers`).
pub const SAMPLED: [&str; 2] = ["sampler", "layers"];

/// Whether `block` is one of [`SAMPLED`]: it has 16 outputs, plays an edit
/// group's hits, and follows its MIDI from one side of Buffer Guard to the
/// other.
pub fn sampled(block: &Block) -> bool {
    matches!(&block.kind, signal::BlockKind::Signal(name) if SAMPLED.contains(&name.as_str()))
}

/// A sampler's hit key selects an edit group instead of a sidechain.
pub fn hit_group(block: &Block) -> Option<u64> {
    if block.unloaded || !sampled(block) {
        return None;
    }
    block.key.as_deref()?.strip_prefix("hits:")?.parse().ok()
}

/// The edit group a sampler explicitly listens to. A written MIDI part
/// takes over from the markers so printing the hits never doubles them.
pub fn sampler_hits(project: &ProjectState, track: TrackId) -> Option<(u64, &signal::Block)> {
    let chain = project.effects.chain(Chain::Track(track))?;
    let layer = effects::plain(chain)?;
    let source = layer.blocks.iter().find_map(|block| Some((hit_group(block)?, block)))?;
    (!project.items.on(track).any(|item| item.kind == midi_item::KIND)).then_some(source)
}

/// A player is also needed for a sampler triggered directly by edits.
pub fn plays_kind(project: &ProjectState, track: TrackId, kind: &str) -> bool {
    let programs = || !project.note_maps.programs(track).is_empty() && project.items.on(track).any(|item| item.kind == patch_change::KIND);
    project.items.on(track).any(|item| item.kind == kind)
        || (kind == midi_item::KIND && (sampler_hits(project, track).is_some() || programs()))
}

/// Whether `track` holds the click as MIDI: a MIDI item whose role is the click.
fn holds_the_click(project: &ProjectState, track: TrackId) -> bool {
    project
        .items
        .on(track)
        .any(|item| item.kind == midi_item::KIND && midi_conventions::Role::of(&item.data) == Some(midi_conventions::Role::Click))
}

/// Whether `track` has a MIDI input in the graph: armed (monitoring is an
/// armed track's only), its input MIDI, and monitored (on or automatic).
pub fn hears_midi_live(project: &ProjectState, track: TrackId) -> bool {
    let strip = project.mixer.strip(track);
    strip.armed && matches!(strip.input, Some(mixer::Input::Midi { .. })) && strip.monitoring != mixer::Monitoring::Off
}

/// Whether `track` has an audio input node: armed, its input audio, and
/// monitored (on, or auto).
pub fn hears_audio_live(project: &ProjectState, track: TrackId) -> bool {
    let strip = project.mixer.strip(track);
    strip.armed
        && matches!(strip.input, Some(mixer::Input::Audio { .. } | mixer::Input::Stereo { .. }))
        && strip.monitoring != mixer::Monitoring::Off
}

/// The graph `project` plays through, on an engine that `makes` these.
/// Nodes are in the order they're best made (each track's fader, then its
/// players, then its effects), connections in the order they merge.
pub fn describe(project: &ProjectState, makes: &Makes<'_>) -> Description<Role> {
    build(project, makes, false, &ItemPlayers::default())
}

/// Playback on a device. Offline copies always take the unassigned master.
pub fn playback(project: &ProjectState, makes: &Makes<'_>) -> Description<Role> {
    build(project, makes, true, &ItemPlayers::default())
}

fn build(project: &ProjectState, makes: &Makes<'_>, device: bool, items: &ItemPlayers) -> Description<Role> {
    let direct = !device
        || project
            .mixer
            .master_outputs
            .first()
            .is_some_and(|out| *out == mixer::MasterOutput::default());
    let mut description = base(direct);
    if device {
        for (i, out) in project.mixer.master_outputs.iter().enumerate().skip(usize::from(direct)) {
            if !out.muted {
                let role = Role::Hardware {
                    start: out.outputs.start,
                    count: out.outputs.count,
                    gain_bits: (out.gain as f32).to_bits(),
                    assignment: i + 1,
                };
                description.connect_ordered(Role::Master, "out", role, "in");
            }
        }
    }
    // Each track's MIDI (where it comes out: a node and its port), and where
    // MIDI sent to it goes.
    let mut midi: Vec<(TrackId, Vec<(Role, &'static str)>)> = Vec::new();
    let mut receivers: Vec<(TrackId, Vec<(Role, &'static str)>)> = Vec::new();
    let master_effects = in_graph(project, makes, Chain::Master);
    let mut dry = Vec::new();
    chain(&mut description, &master_effects, Role::Master, 0, &mut dry);
    let master_entry = entry(&master_effects, Role::Master);

    for track in project.tracks.all() {
        let fader = Role::Fader(track.id);
        description.node_ordered(fader);
        // Its meter reads what its fader puts out (the old engine metered
        // post-fader); its fader plays its automation at the transport's place.
        description
            .connect_ordered(fader, "out", Role::Meter(track.id), "in")
            .connect_ordered(Role::Transport, "timeline", fader, "timeline");
        let plays: Vec<&Plays> = makes
            .players
            .iter()
            .filter(|plays| plays_kind(project, track.id, plays.kind))
            .collect();
        for plays in &plays {
            description.node_ordered(Role::Player {
                track: track.id,
                kind: plays.kind,
            });
        }
        let effects = in_graph(project, makes, Chain::Track(track.id));
        // The track's own sound goes in through its trim, when it has one,
        // then its pre-FX node when a pre-FX envelope plays, then its
        // effects (else its fader).
        let chain_entry = entry(&effects, fader);
        let after_trim = if project.pre_fx_automated(track.id) {
            let pre = Role::PreFx(track.id);
            description
                .node_ordered(pre)
                .connect_ordered(Role::Transport, "timeline", pre, "timeline")
                .connect_ordered(pre, "out", chain_entry, "in");
            pre
        } else {
            chain_entry
        };
        let into = match trimmed(project, track.id) {
            Some(trim) => {
                description.node_ordered(trim).connect_ordered(trim, "out", after_trim, "in");
                trim
            }
            None => after_trim,
        };
        let taps = effects
            .iter()
            .filter(|placed| placed.takes == Takes::AudioWithMidiTap)
            .map(|placed| Role::Effect(placed.id));
        let instrument_placed = effects
            .iter()
            .find(|placed| placed.takes.midi() && placed.takes != Takes::AudioWithMidiTap);
        let instrument = instrument_placed.map(|placed| Role::Effect(placed.id));
        let live_port = instrument_placed.is_some_and(|placed| (makes.live_in)(&placed.block));
        let click = (instrument.is_none() && holds_the_click(project, track.id)).then_some(Role::Click(track.id));
        let mut sources = Vec::new();
        let shaped = shaped(&mut description, &notes_in_graph(project, makes, Chain::Track(track.id)));
        // A track's MIDI from wherever it comes: its outlet, its first
        // instrument, else its click; and through its MIDI sends.
        // Through its MIDI effects first, if it has any.
        let mut route_midi = |description: &mut Description<Role>, from: Role, output: &'static str| {
            let (from, output) = match shaped {
                Some((first, last)) => {
                    description.connect_ordered(from, output, first, "midi");
                    (last, "midi")
                }
                None => (from, output),
            };
            // Several go through the same effects: those are one source.
            if sources.contains(&(from, output)) {
                return;
            }
            sources.push((from, output));
            description.connect_ordered(from, output, Role::MidiOutlet(track.id), "in");
            for tap in taps.clone() {
                description.connect_ordered(from, output, tap, "midi");
            }
            if let Some(instrument) = instrument {
                description.connect_ordered(from, output, instrument, "midi");
            }
            if let Some(click) = click {
                description
                    .connect_ordered(from, output, click, "midi")
                    .connect_ordered(click, "out", into, "in");
            }
        };
        for plays in &plays {
            let player = Role::Player {
                track: track.id,
                kind: plays.kind,
            };
            description.connect_ordered(Role::Transport, "timeline", player, "timeline");
            for port in plays.outputs {
                match Destination::of(port.kind) {
                    Some(Destination::Fader) => {
                        description.connect_ordered(player, port.name, into, "in");
                        if plays.kind == "audio" {
                            for &(address, id) in items.on(track.id) {
                                let player = Role::Player {
                                    track: address,
                                    kind: plays.kind,
                                };
                                let owner = Chain::Item(id);
                                let inserts = in_graph(project, makes, owner);
                                description
                                    .node_ordered(player)
                                    .connect_ordered(Role::Transport, "timeline", player, "timeline")
                                    .connect_ordered(player, port.name, entry(&inserts, into), "in");
                                chain(&mut description, &inserts, into, lanes_of(project, owner), &mut dry);
                            }
                        }
                    }
                    Some(Destination::Midi) => route_midi(&mut description, player, port.name),
                    Some(Destination::Lighting) => {
                        description.connect_ordered(player, port.name, Role::LightingOutlet, "in");
                    }
                    Some(Destination::Video) => {
                        description.connect_ordered(player, port.name, Role::VideoOutlet(track.id), "in");
                    }
                    None => {}
                }
            }
        }
        if hears_midi_live(project, track.id) {
            let live = Role::MidiInput(track.id);
            description
                .node_ordered(live)
                .connect_ordered(Role::Transport, "timeline", live, "timeline");
            // Through MIDI effects, live notes are the track's like any other.
            match instrument.filter(|_| live_port && shaped.is_none()) {
                // Its own input: the instrument tells it from the track's.
                Some(instrument) => {
                    sources.push((live, "out"));
                    for tap in taps.clone() {
                        description.connect_ordered(live, "out", tap, "midi");
                    }
                    description
                        .connect_ordered(live, "out", Role::MidiOutlet(track.id), "in")
                        .connect_ordered(live, "out", instrument, LIVE_PORT);
                }
                None => route_midi(&mut description, live, "out"),
            }
        }
        if hears_audio_live(project, track.id) {
            let input = Role::Input(track.id);
            description
                .node_ordered(input)
                .connect_ordered(Role::Transport, "timeline", input, "timeline")
                .connect_ordered(input, "out", into, "in");
        }
        chain(
            &mut description,
            &effects,
            fader,
            lanes_of(project, Chain::Track(track.id)),
            &mut dry,
        );
        for placed in effects.iter().filter(|placed| (makes.midi_out)(&placed.block)) {
            let effect = Role::Effect(placed.id);
            sources.push((effect, "midi"));
            description.connect_ordered(effect, "midi", Role::MidiOutlet(track.id), "in");
        }
        midi.push((track.id, sources));
        // MIDI sent here plays what this track's own MIDI would: its first
        // instrument (else the click, when it holds the click), and its outlet.
        let mut received = vec![(Role::MidiOutlet(track.id), "in")];
        received.extend(taps.clone().map(|tap| (tap, "midi")));
        received.extend(instrument.map(|instrument| (instrument, "midi")));
        received.extend(click.map(|click| (click, "midi")));
        if let Some((first, last)) = shaped {
            // What they put out goes on from them, even with no MIDI of the
            // track's own to go through them.
            for (to, input) in received.drain(..) {
                description.connect_ordered(last, "midi", to, input);
            }
            if let Some(click) = click {
                description.connect_ordered(click, "out", into, "in");
            }
            received.push((first, "midi"));
        }
        receivers.push((track.id, received));
    }

    // The lighting outlet follows the transport too: what the rig does when
    // it stops (the safety rules' on-stop) starts on the block it stops.
    if description.has_node(&Role::LightingOutlet) {
        description.connect_ordered(Role::Transport, "timeline", Role::LightingOutlet, "timeline");
    }

    for send in project.routing.sends().iter().filter(|send| send.midi.is_some() && !send.muted) {
        let Some(to) = send.to_track_id() else { continue };
        let of =
            |list: &[(TrackId, Vec<(Role, &'static str)>)], track| list.iter().find(|(id, _)| *id == track).map(|(_, roles)| roles.clone());
        let (Some(sources), Some(into)) = (of(&midi, send.from), of(&receivers, to)) else {
            continue;
        };
        for &(from, output) in &sources {
            for &(node, input) in &into {
                description.connect_ordered(from, output, node, input);
            }
        }
    }

    let mix = project.solo_mix();
    let passes = mix.passes(&project.tracks, &project.routing);
    for (n, track) in project.tracks.all().iter().enumerate() {
        let pass = passes.as_ref().map_or(Pass::On, |passes| passes[n]);
        let parent = track
            .parent
            .filter(|parent| project.tracks.get(*parent).is_some())
            .map(|parent| entry(&in_graph(project, makes, Chain::Track(parent)), Role::Fader(parent)));
        let share = match pass {
            Pass::Monitor => Some(master_entry),
            Pass::Feed => None,
            Pass::On | Pass::Off if project.routing.parent_send(track.id) => Some(parent.unwrap_or(master_entry)),
            Pass::On | Pass::Off => None,
        };
        if let Some(share) = share {
            description.connect_ordered(Role::Fader(track.id), "out", share, "in");
        }
    }
    sends(&mut description, project, makes, device);
    // Only now are the sends and child tracks into a bus known. Preserve
    // their summing order. The graph compensates the two paths where
    // they meet, even when an insert changes latency.
    for tap in dry {
        let incoming: Vec<_> = description
            .into_node(&tap.first)
            .filter(|edge| edge.input == "in" && !tap.instruments.contains(&edge.from))
            .map(|edge| (edge.from, edge.output))
            .collect();
        for (from, port) in incoming {
            description.connect_ordered(from, port, tap.end, "dry");
        }
    }
    for track in project.tracks.all() {
        let outlet = Role::MidiOutlet(track.id);
        if project.mixer.strip(track.id).midi_output.is_some() && description.has_node(&outlet) {
            description.connect_ordered(outlet, "out", Role::MidiOutput(track.id), "in");
        }
    }
    // Keep the master and all its metering intact. Only the device's
    // listening outlet switches to the sum of the selected strip taps.
    if device && project.mixer.soloing() && matches!(project.mixer.solo_mode, mixer::SoloMode::Pfl | mixer::SoloMode::Afl) {
        let disconnect = description
            .connections()
            .iter()
            .filter(|c| matches!(c.to, Role::Outlet | Role::Hardware { start: 0..=1, .. }))
            .cloned()
            .collect();
        description = description.with(&graph::Changes {
            disconnect,
            connect: Vec::new(),
            add: Vec::new(),
            remove: Vec::new(),
        });
        for (id, _) in mix.strips().filter(|(id, strip)| strip.soloed && !project.vca_control(*id)) {
            let fader = Role::Fader(id);
            if !description.has_node(&fader) {
                continue;
            }
            if project.mixer.solo_mode == mixer::SoloMode::Afl {
                description.connect_ordered(fader, "out", Role::Outlet, "in");
            } else {
                let sources: Vec<_> = description
                    .into_node(&fader)
                    .filter(|c| c.input == "in")
                    .map(|c| (c.from, c.output))
                    .collect();
                for (from, output) in sources {
                    description.connect_ordered(from, output, Role::Outlet, "in");
                }
            }
        }
    }
    house::keep(project, description, device)
}

/// Where a send's sound goes: its destination track's entry (its first
/// effect that takes sound, else its fader), or, into the destination's
/// channels 3 and up, its keyed effects ([`keyed`]; the old engine's
/// `to_sidechain`: a send into a sidechain, nowhere when nothing there
/// takes one); a hardware send, the outlet.
fn destination(project: &ProjectState, makes: &Makes<'_>, send: &Send, device: bool) -> Vec<(Role, &'static str)> {
    match send.to {
        routing::Destination::Track { track, channels } => {
            let effects = in_graph(project, makes, Chain::Track(track));
            let lanes = lanes_of(project, Chain::Track(track));
            let head = effects.iter().find(|placed| placed.takes.audio());
            if channels.start >= 2
                && lanes > 0
                && let Some(head) = head
            {
                // A wide chain: into the lanes of its channels, at its head.
                let first = channels.start as usize / 2;
                let last = (channels.start as usize + channels.count.max(1) as usize - 1) / 2;
                (first..=last.min(lanes))
                    .filter_map(lane)
                    .map(|name| (Role::Effect(head.id), name))
                    .collect()
            } else if channels.start >= 2 {
                keyed(&effects, makes, channels)
                    .into_iter()
                    .map(|placed| (Role::Effect(placed.id), "key"))
                    .collect()
            } else {
                vec![(entry(&effects, Role::Fader(track)), "in")]
            }
        }
        routing::Destination::Hardware { outputs } if outputs.start == 0 && outputs.count == 2 => vec![(Role::Outlet, "in")],
        routing::Destination::Hardware { outputs } if device => vec![(
            Role::Hardware {
                start: outputs.start,
                count: outputs.count,
                gain_bits: 1f32.to_bits(),
                assignment: 0,
            },
            "in",
        )],
        routing::Destination::Hardware { .. } => Vec::new(),
    }
}

/// The effects of a chain a send into its `channels` (3 and up) keys: each
/// with a `key` input whose block says it listens ([`Block::key`] set, as
/// an import marks the plug-ins its DAW fed those channels) to those
/// channels (`sidechain:5-6`: its sidechain reads 5 and 6; a key that names
/// none hears any); none marked, the first with a `key` input.
fn keyed<'p, 's>(effects: &'p [Placed<'s>], makes: &Makes<'_>, channels: routing::Channels) -> Vec<&'p Placed<'s>> {
    let keys: Vec<&Placed<'s>> = effects.iter().filter(|placed| (makes.key_in)(&placed.block)).collect();
    if keys.iter().any(|placed| placed.block.key.is_some()) {
        keys.into_iter()
            .filter(|placed| placed.block.key.as_deref().is_some_and(|key| listens(key, channels)))
            .collect()
    } else {
        keys.into_iter().take(1).collect()
    }
}

/// The channels the sidechain of `block`, on a wide `chain`, hears: those
/// its key names, or where it hears any, the first past the pair that is
/// already its pins' (3 and 4) that something is sent to. None: its pins say.
pub fn key_of(project: &ProjectState, chain: Chain, block: &Block) -> Option<routing::Channels> {
    let key = block.key.as_deref()?;
    let sent = || {
        project.routing.sends().iter().filter_map(|send| match (chain, send.to) {
            (Chain::Track(id), routing::Destination::Track { track, channels })
                if id == track && channels.start >= 2 && send.audio.is_some() =>
            {
                Some(channels)
            }
            _ => None,
        })
    };
    named_by(key).or_else(|| sent().min_by_key(|channels| channels.start).filter(|channels| channels.start >= 4))
}

/// Whether a block whose key is `key` hears a send into `channels`: a
/// `sidechain:a-b` (1-based) one where they overlap; any other, always.
fn listens(key: &str, channels: routing::Channels) -> bool {
    named_by(key).is_none_or(|named| named.start < channels.start + channels.count && channels.start < named.start + named.count)
}

/// The channels a block's key names (`sidechain:5-6`), if it names any.
pub fn named_by(key: &str) -> Option<routing::Channels> {
    let (first, last) = key.strip_prefix("sidechain:")?.split_once('-')?;
    let (first, last) = (first.parse::<u32>().ok()?, last.parse::<u32>().ok()?);
    (1 <= first && first <= last).then(|| routing::Channels {
        start: first - 1,
        count: last - first + 1,
    })
}

/// Where a pre-fader send takes a stereo pair past the first. Audio
/// effects run inside wide slots. A MIDI-only sampler exposes its own
/// returns directly and needs no audio input or pin map.
fn return_pair(project: &ProjectState, makes: &Makes<'_>, send: &Send) -> Option<(Role, &'static str)> {
    const RETURNS: [&str; 15] = [
        "main2", "main3", "main4", "main5", "main6", "main7", "main8", "main9", "main10", "main11", "main12", "main13", "main14", "main15",
        "main16",
    ];
    let audio = send.audio?;
    if send.tap != Tap::PreFader || audio.count != 2 || audio.start < 2 || audio.start % 2 != 0 {
        return None;
    }
    let pair = audio.start as usize / 2;
    let owner = Chain::Track(send.from);
    let effects = in_graph(project, makes, owner);
    if let Some(source) = effects.iter().rev().find(|p| p.takes == Takes::Midi && sampled(&p.block)) {
        return Some((Role::Effect(source.id), *RETURNS.get(pair - 1)?));
    }
    if pair > lanes_of(project, owner) {
        return None;
    }
    let last = effects.iter().rev().find(|p| p.takes.audio())?;
    Some((Role::Effect(last.id), lane(pair)?))
}

/// Every send that carries sound as a [`Role::Send`], from its tap to its
/// destination. Its tap, as the old engine's (`render/node.rs`): pre-FX,
/// what goes into the track's chain (its media, its children, what it
/// receives); pre-fader, what comes out of the chain into its fader;
/// post-fader, the fader's output. The destinations are wired first, so a
/// pre-FX tap takes what the track receives through sends too. A muted
/// send is in the graph, silent (its level is the assembly's), so muting
/// one never changes the graph.
fn sends(description: &mut Description<Role>, project: &ProjectState, makes: &Makes<'_>, device: bool) {
    let sounding: Vec<(&Send, (Role, &'static str))> = project
        .routing
        .sends()
        .iter()
        .filter(|send| send.audio.is_some_and(|channels| channels.start == 0) || return_pair(project, makes, send).is_some())
        .filter(|send| project.tracks.get(send.from).is_some())
        .flat_map(|send| destination(project, makes, send, device).into_iter().map(move |to| (send, to)))
        .collect();
    for (send, (to, input)) in &sounding {
        description.connect_ordered(Role::Send(send.id), "out", *to, input).connect_ordered(
            Role::Transport,
            "timeline",
            Role::Send(send.id),
            "timeline",
        );
    }
    let mut tapping: Vec<&Send> = sounding.iter().map(|(send, _)| *send).collect();
    // A send keying several effects is tapped once.
    tapping.dedup_by_key(|send| send.id);
    let taps: Vec<(SendId, Vec<(Role, &'static str)>)> = tapping
        .into_iter()
        .map(|send| {
            if send.audio.is_some_and(|c| c.start > 0) {
                return (send.id, return_pair(project, makes, send).into_iter().collect());
            }
            let track = send.from;
            let fader = Role::Fader(track);
            let effects = in_graph(project, makes, Chain::Track(track));
            let into = |node: Role| -> Vec<(Role, &'static str)> {
                let chain: Vec<Role> = effects.iter().map(|placed| Role::Effect(placed.id)).collect();
                description
                    .connections()
                    .iter()
                    .filter(|c| c.to == node && c.input == "in" && !(node != fader && chain.contains(&c.from)))
                    .map(|c| (c.from, c.output))
                    .collect()
            };
            let from = match send.tap {
                Tap::PreFx => into(entry(&effects, fader)),
                Tap::PreFader => into(fader),
                Tap::PostFader => vec![(fader, "out")],
            };
            (send.id, from)
        })
        .collect();
    for (id, from) in taps {
        for (node, output) in from {
            description.connect_ordered(node, output, Role::Send(id), "in");
        }
    }
}

/// A track's MIDI effects put in, each into the next, following the
/// transport: the first and the last, if there are any.
fn shaped(description: &mut Description<Role>, notes: &[Placed<'_>]) -> Option<(Role, Role)> {
    let nodes: Vec<Role> = notes.iter().map(|placed| Role::Effect(placed.id)).collect();
    for node in &nodes {
        description
            .node_ordered(*node)
            .connect_ordered(Role::Transport, "timeline", *node, "timeline");
    }
    for pair in nodes.windows(2) {
        description.connect_ordered(pair[0], "midi", pair[1], "midi");
    }
    Some((*nodes.first()?, *nodes.last()?))
}

struct PhaseInput {
    first: Role,
    end: Role,
    instruments: Vec<Role>,
}

/// `effects` in order, the last into `then`. Each effect that takes sound
/// hears what came before it (the previous effect, and any instrument since);
/// an instrument takes no sound, so it adds its own to what goes on. One
/// hears the transport's timeline: its automation plays at the
/// transport's place, and an effect that follows the tempo reads it.
fn chain(description: &mut Description<Role>, effects: &[Placed<'_>], then: Role, lanes: usize, dry: &mut Vec<PhaseInput>) {
    let mut pending: Vec<Role> = Vec::new();
    // On a wide chain: the last effect that takes sound, whose lanes go on.
    let mut last_wide: Option<Role> = None;
    let mut start = 0;
    for (index, Placed { id, takes, block }) in effects.iter().enumerate() {
        let node = Role::Effect(*id);
        description.node_ordered(node);
        description.connect_ordered(Role::Transport, "timeline", node, "timeline");
        if takes.audio() {
            for from in pending.drain(..) {
                description.connect_ordered(from, "out", node, "in");
            }
            if lanes > 0 {
                if let Some(before) = last_wide {
                    for k in 1..=lanes {
                        let name = lane(k).expect("within the most lanes");
                        description.connect_ordered(before, name, node, name);
                    }
                }
                last_wide = Some(node);
            }
        }
        pending.push(node);
        let phase = block.phase;
        if phase.is_some() && effects.get(index + 1).is_some_and(|next| next.block.phase == phase) {
            continue;
        }
        if let (Some(phase), Effect::Block(last)) = (phase, *id) {
            let end = Role::Phase(PhaseRun { last, phase });
            description
                .node_ordered(end)
                .connect_ordered(Role::Transport, "timeline", end, "timeline");
            let group = &effects[start..=index];
            let instruments: Vec<_> = group.iter().take_while(|p| !p.takes.audio()).map(|p| Role::Effect(p.id)).collect();
            if let Some(first) = group.get(instruments.len()) {
                dry.push(PhaseInput {
                    first: Role::Effect(first.id),
                    end,
                    instruments,
                });
            } else {
                // A group consisting only of instruments adds to the
                // previous sound. Bypass removes only those instruments.
                for &from in pending.iter().filter(|from| !instruments.contains(from)) {
                    description.connect_ordered(from, "out", end, "dry");
                }
            }
            for from in pending.drain(..) {
                description.connect_ordered(from, "out", end, "in");
            }
            pending.push(end);
        }
        start = index + 1;
    }
    for from in pending {
        description.connect_ordered(from, "out", then, "in");
    }
}

#[cfg(test)]
mod tests;
