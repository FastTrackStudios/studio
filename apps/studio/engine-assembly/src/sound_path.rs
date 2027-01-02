//! The open song's strips as the faders play them, for a sound traced to the
//! master ([`sound_path::trace`]).

use project::ProjectState;
use render::{ListenError, SoundTraced, TraceSound};
use routing::SendId;
use sound_path::{Plays, Strips};
use strip_fader::{Lanes, Settings, strips};
use track::TrackId;

/// What `asked` names, from its recordings to the master, as `song` has it
/// (`listen.trace_sound`, and a window's own copy of the song).
///
/// # Errors
///
/// The request's own refusal, and a track that isn't there.
pub fn traced(song: &ProjectState, asked: &TraceSound) -> Result<SoundTraced, ListenError> {
    sound_path::trace(song, &Faders(song), asked)
}

struct Faders<'a>(&'a ProjectState);

fn plays(settings: &Settings, lanes: &Lanes, at: f64) -> Plays {
    let gains = lanes.gains(settings, at, 0.0);
    let moved = Lanes {
        vca: None,
        ..lanes.clone()
    };
    let led = lanes.vca.as_ref().is_some_and(|vca| vca.lane.is_some() || vca.mute.is_some());
    Plays {
        gains: [gains.ll, gains.lr, gains.rl, gains.rr].map(f64::from),
        automated: led || !moved.is_empty(),
    }
}

impl Strips for Faders<'_> {
    fn trim(&self, track: TrackId) -> Plays {
        plays(&strips::trim_settings(self.0, track), &Lanes::default(), 0.0)
    }

    fn pre_fx(&self, track: TrackId, at: f64) -> Plays {
        plays(&strips::PRE_FX, &strips::pre_fx_lanes(self.0, track), at)
    }

    /// Whatever is soloed: a solo is for listening, not the mix.
    fn fader(&self, track: Option<TrackId>, at: f64) -> Plays {
        let Some(track) = track else {
            return plays(&strips::master_settings(self.0), &strips::master_lanes(self.0), at);
        };
        let silent = self.0.mixer.strip(track).muted
            || self.0.mixer.in_a_muted_folder(&self.0.tracks, track)
            || self.0.vca_control(track)
            || self.0.vca_muted(track);
        let settings = Settings {
            silent,
            ..strips::track_settings(self.0, track)
        };
        plays(&settings, &strips::track_lanes(self.0, track), at)
    }

    fn send(&self, send: SendId, at: f64) -> Plays {
        let muted = self.0.routing.send(send).is_none_or(|send| send.muted);
        let settings = Settings {
            silent: muted,
            ..strips::send_settings(self.0, send)
        };
        plays(&settings, &strips::send_lanes(self.0, send), at)
    }
}
