//! Following the show, whatever leads it: every app's one follower.
//!
//! An app picks a [`Source`] (our Studio/Session, or Ignition following
//! Live, over the show link; Ableton Live through Studio Link) and reads,
//! each tick, how the link stands ([`SyncStatus`]: waiting, up, lost) and where
//! the show is ([`Followed`]: the setlist entry, the seconds into its
//! song, playing or not, the section). What it does with that is its own:
//! Ignition steers its engine there ([`Steering`]), Signal moves its chart
//! cursor and plays the section's patch, and a player of the reference
//! chases it ([`FollowClock`]: bent toward it, or jumped when far out).
//!
//! Nothing here sleeps, spawns or opens a socket: the app's assembly dials
//! the carrier and polls the follower from its own clock (milliseconds),
//! so the rules are tested with plain values.

use carrier::CarrierRef;
use show_follow::{Ask, Here, SetFiles, Step, Wanted};
use show_link::{ShowLink, Status};

/// What leads the show this app follows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// Our Studio, Session, or an Ignition that follows Live, over the
    /// show link: `host[:port]`.
    Studio { address: String },
    /// Ableton Live through its Studio Link: its address or name.
    Ableton { host: String },
}

impl Source {
    /// The source as a person reads it: "Studio @ voyager.local:47711".
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Source::Studio { address } => format!("Studio @ {address}"),
            Source::Ableton { host } => format!("Ableton @ {host}"),
        }
    }
}

/// How the link to the source stands.
#[derive(Debug, Clone, PartialEq)]
pub enum SyncStatus {
    /// Nothing heard yet, and why when it's known (the pass, the address).
    Waiting { why: Option<String> },
    /// Heard; the last round trip.
    Up { rtt_ms: f64 },
    /// Heard before, nothing for `quiet_ms`: following on from the last
    /// word (playing on), never stopping by itself.
    Lost { quiet_ms: f64 },
}

impl SyncStatus {
    /// Its kind in a word: waiting, up, lost.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            SyncStatus::Waiting { .. } => "waiting",
            SyncStatus::Up { .. } => "up",
            SyncStatus::Lost { .. } => "lost",
        }
    }
}

/// Where the followed show is now, on this device's clock.
#[derive(Debug, Clone, PartialEq)]
pub struct Followed {
    /// The setlist entry of the song playing (the set file's id).
    pub entry: Option<u64>,
    /// The setlist that entry is of (an entry is numbered within its set).
    pub setlist: Option<String>,
    /// Seconds into that song's own timeline.
    pub seconds: f64,
    pub playing: bool,
    /// The section there, by name, when the source says.
    pub section: Option<String>,
    /// Which section of that name, from 1 (1 when the source doesn't say).
    pub nth: u32,
    /// The show's playback rate (1: as recorded; a tempo change moves it).
    pub rate: f64,
    /// The part of the song it goes round, seconds, while it plays.
    pub looping: Option<(f64, f64)>,
}

impl Followed {
    /// What an engine steers to ([`Steering`]).
    #[must_use]
    pub fn wanted(&self) -> Wanted {
        Wanted {
            entry: self.entry,
            seconds: self.seconds,
            playing: self.playing,
        }
    }
}

/// The follower of one [`Source`].
pub struct Follower {
    source: Source,
    show: ShowLink,
}

impl Follower {
    /// Following the Studio at `address` over `carrier` (the show link,
    /// dialled by the app's assembly).
    #[must_use]
    pub fn studio(address: impl Into<String>, carrier: CarrierRef) -> Follower {
        Follower {
            source: Source::Studio { address: address.into() },
            show: ShowLink::new(carrier),
        }
    }

    /// What it follows.
    #[must_use]
    pub fn source(&self) -> &Source {
        &self.source
    }

    /// What came since the last poll taken, pings sent, at `now` (ms, this
    /// device's clock). Whether a new word came.
    pub fn poll(&mut self, now: f64) -> bool {
        self.show.poll(now)
    }

    /// How the link stands at `now`; `trouble` is why the carrier isn't
    /// joined, when it says (shown while waiting).
    #[must_use]
    pub fn sync(&self, now: f64, trouble: Option<String>) -> SyncStatus {
        match self.show.status(now) {
            Status::Waiting => SyncStatus::Waiting { why: trouble },
            Status::Up { rtt_ms } => SyncStatus::Up { rtt_ms },
            Status::Lost { quiet_ms } => SyncStatus::Lost { quiet_ms },
        }
    }

    /// Where the show is at `now`: none until the source is heard.
    #[must_use]
    pub fn followed(&self, now: f64) -> Option<Followed> {
        let wanted = self.show.wanted(now)?;
        Some(Followed {
            entry: wanted.entry,
            setlist: self.show.setlist().map(str::to_owned),
            seconds: wanted.seconds,
            playing: wanted.playing,
            section: self.show.section().map(str::to_owned),
            nth: self.show.cue().and_then(|cue| cue.nth).unwrap_or(1).max(1),
            rate: self.show.rate(),
            looping: self.show.looping(),
        })
    }

    /// The setlist entry it last said it's in.
    #[must_use]
    pub fn entry(&self) -> Option<u64> {
        self.show.cue()?.entry
    }

    /// A press here (play, stop, a seek, another song) asked of the
    /// source instead. Whether it went (joined).
    pub fn ask(&mut self, ask: Ask) -> bool {
        self.show.ask(ask)
    }

    /// The move the source has queued within its song.
    #[must_use]
    pub fn queued(&self) -> Option<&setlist::QueuedMove> {
        self.show.cue()?.queued.as_ref()
    }

    /// How long the source has been quiet at `now`, ms: none until it's
    /// heard.
    #[must_use]
    pub fn quiet(&self, now: f64) -> Option<f64> {
        self.show.quiet(now)
    }

    /// What the source's songs are made of, asked; whether it went.
    pub fn ask_files(&mut self) -> bool {
        self.show.ask_files()
    }

    /// Its answer, once.
    pub fn take_files(&mut self) -> Option<SetFiles> {
        self.show.take_files()
    }
}

/// A song asked for isn't asked for again sooner, ms (it may still be
/// loading).
pub const SONG_AGAIN_MS: f64 = 2_000.0;
/// A seek isn't sent again sooner, ms (the transport takes it on a block).
pub const SEEK_AGAIN_MS: f64 = 250.0;

/// An engine's moves to be where the followed show is
/// ([`show_follow::steer`]), not repeated while one is still landing.
#[derive(Debug, Default)]
pub struct Steering {
    song_asked: Option<(u64, f64)>,
    seeked: Option<f64>,
}

impl Steering {
    /// What the engine `here` does at `now` (ms) to be where `wanted` is:
    /// nothing while the song it asked for is still opening, no second
    /// seek before the first lands.
    pub fn steps(&mut self, here: Here, wanted: Wanted, now: f64) -> Vec<Step> {
        let mut steps = Vec::new();
        for step in show_follow::steer(here, wanted) {
            match step {
                Step::GoToSong { entry } => {
                    if self
                        .song_asked
                        .is_some_and(|(asked, at)| asked == entry && now - at < SONG_AGAIN_MS)
                    {
                        return steps;
                    }
                    self.song_asked = Some((entry, now));
                }
                Step::Seek { .. } => {
                    if self.seeked.is_some_and(|at| now - at < SEEK_AGAIN_MS) {
                        continue;
                    }
                    self.seeked = Some(now);
                }
                Step::Play | Step::Stop => {}
            }
            steps.push(step);
        }
        steps
    }
}

/// A song's section: where it starts and ends (seconds) and its name.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub start: f64,
    pub end: f64,
    pub name: String,
}

/// The name of the section `seconds` falls in (its start in, its end
/// out); none before the first, after the last, or between two.
#[must_use]
pub fn section_at(spans: &[Span], seconds: f64) -> Option<&str> {
    spans
        .iter()
        .find(|span| span.start <= seconds && seconds < span.end)
        .map(|span| span.name.as_str())
}

/// Which of `spans`' sections of its name the one at `seconds` is, from 1:
/// counted among the song's, whatever its markers' capitals.
#[must_use]
pub fn nth_at(spans: &[Span], seconds: f64) -> Option<u32> {
    let on = spans.iter().find(|span| span.start <= seconds && seconds < span.end)?;
    let name = on.name.trim();
    let before = spans
        .iter()
        .filter(|span| span.start < on.start && span.name.trim().eq_ignore_ascii_case(name));
    u32::try_from(before.count() + 1).ok()
}

/// How long a host keeps a song's sections before reading them again
/// (an edit to its markers), ms.
pub const SECTIONS_AGAIN_MS: f64 = 2_000.0;

/// A host's copy of the open song's sections: read again when the song
/// changes and every [`SECTIONS_AGAIN_MS`] (reading them may copy the
/// whole project, too much for every tick).
#[derive(Debug, Default)]
pub struct Sections {
    read: Option<(Option<u64>, f64)>,
    spans: Vec<Span>,
}

impl Sections {
    /// Those last read: of a song playing out, the next open already.
    pub fn kept(&self) -> &[Span] {
        &self.spans
    }

    /// The sections of `entry` at `now` (ms): those kept, or `read()`'s.
    pub fn of(&mut self, entry: Option<u64>, now: f64, read: impl FnOnce() -> Vec<Span>) -> &[Span] {
        let fresh = self.read.is_some_and(|(kept, at)| kept == entry && now - at < SECTIONS_AGAIN_MS);
        if !fresh {
            self.spans = read();
            self.read = Some((entry, now));
        }
        &self.spans
    }
}

/// How a player chases the followed show.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChaseRules {
    /// Out by more than this, seconds, playing: a jump, not a bend.
    pub jump_after: f64,
    /// Stopped, put on the show's place when out by more than this.
    pub parked_within: f64,
    /// The most the rate is bent toward the show, as a fraction (0.01:
    /// one percent, about 17 cents).
    pub max_bend: f64,
    /// How long a bend takes to close the gap, seconds (the bend is the
    /// gap over this, at most [`max_bend`](Self::max_bend)).
    pub catch_up: f64,
    /// A rate changed by more than this is a tempo change: resynced.
    pub tempo_change: f64,
}

impl ChaseRules {
    /// The reference heard while following: small gaps bent away
    /// (inaudibly slowly), a jump only when well out.
    pub const AUDIO: ChaseRules = ChaseRules {
        jump_after: 0.150,
        parked_within: 0.005,
        max_bend: 0.01,
        catch_up: 0.5,
        tempo_change: 0.001,
    };
    /// The lights (no pitch to hear): a jump as soon as [`show_follow::SEEK_AFTER`].
    pub const LIGHTS: ChaseRules = ChaseRules {
        jump_after: show_follow::SEEK_AFTER,
        parked_within: show_follow::PARKED_WITHIN,
        max_bend: 0.0,
        catch_up: 0.5,
        tempo_change: 0.001,
    };
}

/// What a player does, this block, to be where the followed show is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Chase {
    /// Stay as it is: stopped and on the show's place.
    Hold,
    /// Play on at `rate` (the show's, bent toward it).
    Play { rate: f64 },
    /// Go to `seconds` of song `entry` and play there (or stay stopped) at
    /// `rate`: another song, play or stop, a tempo change, or out by more
    /// than the rules let a bend close.
    Jump {
        entry: Option<u64>,
        seconds: f64,
        playing: bool,
        rate: f64,
    },
}

/// A player's clock locked to the followed show: each block, where the
/// show is ([`Followed`], on this device's clock) and where the player is
/// ([`Here`]) give what it does ([`Chase`]). Holds no heap: callable from
/// a player's block loop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FollowClock {
    rules: ChaseRules,
    /// The show's rate at the last chase (a change of it is a tempo change).
    rate: Option<f64>,
}

impl FollowClock {
    #[must_use]
    pub fn new(rules: ChaseRules) -> FollowClock {
        FollowClock { rules, rate: None }
    }

    /// What the player at `here` does to be where `show` is.
    pub fn chase(&mut self, show: &Followed, here: Here) -> Chase {
        let rules = self.rules;
        let tempo_changed = self.rate.is_some_and(|rate| (rate - show.rate).abs() > rules.tempo_change);
        self.rate = Some(show.rate);
        let mut gap = show.seconds - here.seconds;
        if let Some((start, end)) = show.looping {
            // One of them round already, the other about to: that near.
            let length = end - start;
            let inside = |at: f64| (start..=end).contains(&at);
            if inside(show.seconds) && inside(here.seconds) && gap.abs() > length / 2.0 {
                gap -= length.copysign(gap);
            }
        }
        let jump = Chase::Jump {
            entry: show.entry,
            seconds: show.seconds,
            playing: show.playing,
            rate: show.rate,
        };
        if show.entry != here.entry || show.playing != here.playing || tempo_changed {
            return jump;
        }
        if !show.playing {
            return if gap.abs() > rules.parked_within { jump } else { Chase::Hold };
        }
        if gap.abs() > rules.jump_after {
            return jump;
        }
        let bend = (gap / rules.catch_up).clamp(-rules.max_bend, rules.max_bend);
        Chase::Play {
            rate: show.rate * (1.0 + bend),
        }
    }
}

/// A move an engine makes to chase the followed show.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Move {
    GoToSong {
        entry: u64,
    },
    Seek {
        seconds: f64,
    },
    Play,
    Stop,
    /// Play at this rate (the show's, bent toward it).
    Rate {
        rate: f64,
    },
}

/// A rate isn't sent again sooner than this, ms (a transport takes it on a
/// block; the followed clock's own lock sends no oftener).
pub const RATE_EVERY_MS: f64 = 50.0;
/// A rate this close to the last sent isn't sent.
pub const RATE_STEP: f64 = 0.000_2;

/// An engine chasing the followed show by its [`FollowClock`]: another
/// song asked for once while it opens ([`Steering`]), then a jump seeked
/// no oftener than [`SEEK_AGAIN_MS`], a bend sent as a rate no oftener
/// than [`RATE_EVERY_MS`].
#[derive(Debug)]
pub struct Chaser {
    clock: FollowClock,
    steering: Steering,
    /// The rate last sent, and when.
    rate: (f64, f64),
    seeked: Option<f64>,
    /// Another song was asked for, and isn't kept in time with yet.
    opened: bool,
}

/// A song asked for that isn't open after this, ms, won't be: it isn't
/// here.
pub const SONG_REFUSED_MS: f64 = 500.0;

impl Chaser {
    #[must_use]
    pub fn new(rules: ChaseRules) -> Chaser {
        Chaser {
            clock: FollowClock::new(rules),
            steering: Steering::default(),
            rate: (1.0, f64::NEG_INFINITY),
            seeked: None,
            opened: false,
        }
    }

    /// The engine plays at `rate` now: another than was sent, set by hand,
    /// is put back.
    pub fn plays_at(&mut self, rate: f64) {
        self.rate.0 = rate;
    }

    /// The moves the engine at `here` makes at `now` (ms) to be where
    /// `show` is.
    pub fn moves(&mut self, show: &Followed, here: Here, now: f64) -> Vec<Move> {
        if show.entry != here.entry {
            // Another song: opened first, as the steering does.
            self.opened = true;
            let refused = self
                .steering
                .song_asked
                .is_some_and(|(asked, at)| Some(asked) == show.entry && now - at >= SONG_REFUSED_MS);
            // Not here: the song before never plays on in its place, nor
            // once the show has stopped.
            let stop = ((refused || (show.entry.is_some() && !show.playing)) && here.playing).then_some(Move::Stop);
            return self
                .steering
                .steps(here, show.wanted(), now)
                .into_iter()
                .filter_map(|step| match step {
                    Step::GoToSong { entry } => Some(Move::GoToSong { entry }),
                    _ => None,
                })
                .chain(stop)
                .collect();
        }
        self.steering.song_asked = None;
        let mut moves = Vec::new();
        // Just opened, it's put in time at once: bent there, it would be out
        // for the song's first seconds.
        let late = show.seconds - here.seconds;
        if std::mem::take(&mut self.opened)
            && show.playing
            && here.playing
            && late.abs() > show_follow::SEEK_AFTER
            && late.abs() <= self.clock.rules.jump_after
        {
            self.seeked = Some(now);
            moves.push(Move::Seek { seconds: show.seconds });
            return moves;
        }
        match self.clock.chase(show, here) {
            Chase::Hold => {}
            Chase::Play { rate } => self.rate_to(rate, now, false, &mut moves),
            Chase::Jump {
                seconds, playing, rate, ..
            } => {
                if self.seeked.is_none_or(|at| now - at >= SEEK_AGAIN_MS) {
                    self.seeked = Some(now);
                    moves.push(Move::Seek { seconds });
                }
                self.rate_to(rate, now, true, &mut moves);
                match (playing, here.playing) {
                    (true, false) => moves.push(Move::Play),
                    (false, true) => moves.push(Move::Stop),
                    _ => {}
                }
            }
        }
        moves
    }

    fn rate_to(&mut self, rate: f64, now: f64, now_anyway: bool, moves: &mut Vec<Move>) {
        // The transport's own limits: past them it plays on at the old rate.
        let rate = rate.clamp(0.25, 4.0);
        let (sent, at) = self.rate;
        if (rate - sent).abs() > RATE_STEP && (now_anyway || now - at >= RATE_EVERY_MS) {
            self.rate = (rate, now);
            moves.push(Move::Rate { rate });
        }
    }
}

#[cfg(test)]
mod tests;
