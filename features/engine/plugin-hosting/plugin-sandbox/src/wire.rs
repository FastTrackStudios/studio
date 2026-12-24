//! What the engine and a child say over the child's pipes: small messages,
//! one JSON line each. The engine asks ([`Request`]) and the child answers
//! ([`Answer`]); the other way, a plug-in in the child calls the engine's
//! actions ([`Call`], `host-actions/1`) and the engine replies ([`Reply`]).
//! Each kind has its own prefix, so a reader tells them apart.
//!
//! Every line the protocol writes starts with [`PREFIX`]; a reader skips
//! any other line, so a plug-in that prints to the child's stdout can't
//! garble a message (it costs a skipped line, nothing more).

use std::{
    io::{self, BufRead, Write},
    path::PathBuf,
};

use parameters::{Normalized, ParameterId};
use plugin_host::{Descriptor, InstanceAction, InstanceId, PluginError, State, TrackTimeline};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// What starts every request and answer line.
pub const PREFIX: &str = "FTS-SANDBOX/1 ";
/// What starts every call and reply line (the child's calls of the engine).
pub const CALL_PREFIX: &str = "FTS-SANDBOX-CALL/1 ";

/// A request for one of the child's instances, named by the engine's id
/// for it (the child's host has its own).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Asked {
    pub instance: InstanceId,
    pub request: Request,
}

/// What the engine asks a child, of one of its instances. A child hosts
/// every instance of one plug-in, so a process is made per plug-in, not
/// per instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Request {
    /// Load `plugin` (its descriptor, with the file it's in) and make the
    /// instance. The first request for each instance; the plug-in's file is
    /// opened by the first of them.
    Load {
        plugin: Descriptor,
    },
    /// Stop serving the instance's blocks and let it go. The child ends
    /// when the engine closes its pipe, not when it has no instance.
    Release,
    /// The instance as it is (`plugin_host::Instance`).
    Instance,
    /// A lifecycle step (the action's instance is ignored).
    Execute {
        action: InstanceAction,
    },
    Parameters,
    Value {
        parameter: ParameterId,
    },
    SetValue {
        parameter: ParameterId,
        value: Normalized,
    },
    ValueText {
        parameter: ParameterId,
        value: Normalized,
    },
    TextValue {
        parameter: ParameterId,
        text: String,
    },
    Changes,
    SaveState,
    LoadState {
        state: State,
    },
    /// Run its main `channels` wide, when it has that layout (inactive
    /// only). Answers its ports, as they are after.
    SetMainChannels {
        channels: u16,
    },
    /// Whether it's rendered offline (inactive only).
    SetOffline {
        offline: bool,
    },
    OpenEditor,
    CloseEditor,
    /// Serve the instance's blocks from the region at `region`, at `rate`
    /// (replacing any region served before). Answers its latency.
    Sound {
        region: PathBuf,
        rate: f32,
    },
    /// Stop serving blocks: the engine dropped the sound.
    Silence,
    /// Its track's timeline now (`host-timeline/1`).
    SetTimeline {
        timeline: Option<TrackTimeline>,
    },
    /// Whether its plug-in claimed the timeline's playback.
    PlaybackClaimed,
}

/// A plug-in's call of the engine's actions (`host-actions/1`), as the
/// child forwards it. Subscriptions don't cross: a subscriber is the
/// plug-in's, in the child (its `timeline` topic is answered there).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "call", rename_all = "snake_case")]
pub enum Call {
    List,
    Describe { id: String },
    Run { id: String, args_json: String },
    LoadFile { reference: String, blake3: Option<String> },
}

/// Why a call failed, as `host-actions/1` says it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "failed", rename_all = "snake_case")]
pub enum CallError {
    Unsupported,
    NotFound { what: String },
    Failed { why: String },
}

/// A numbered call, and its numbered reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Called {
    pub number: u64,
    pub call: Call,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    pub number: u64,
    /// Text for `list`, `describe` and `run`; bytes for `load_file`.
    pub answer: Result<serde_json::Value, CallError>,
}

/// A line read: the main conversation's, or a call's.
#[derive(Debug, Clone, PartialEq)]
pub enum Line<T, U> {
    Main(T),
    Call(U),
}

/// An answer: the value asked for (JSON), or why not.
pub type Answer = Result<serde_json::Value, PluginError>;

/// Write `message` as one protocol line.
///
/// # Errors
///
/// The pipe is closed or broken.
pub fn send(to: &mut dyn Write, message: &impl Serialize) -> io::Result<()> {
    let json = serde_json::to_string(message).map_err(io::Error::other)?;
    writeln!(to, "{PREFIX}{json}")?;
    to.flush()
}

/// Write `message` as one call or reply line.
///
/// # Errors
///
/// The pipe is closed or broken.
pub fn send_call(to: &mut dyn Write, message: &impl Serialize) -> io::Result<()> {
    let json = serde_json::to_string(message).map_err(io::Error::other)?;
    writeln!(to, "{CALL_PREFIX}{json}")?;
    to.flush()
}

/// The next line of either kind, read as `T` (the main conversation's) or
/// `U` (a call's); `None` when the pipe has closed.
///
/// # Errors
///
/// The pipe broke, or a line isn't what its prefix says.
pub fn receive_either<T: DeserializeOwned, U: DeserializeOwned>(from: &mut dyn BufRead) -> io::Result<Option<Line<T, U>>> {
    let mut line = String::new();
    loop {
        line.clear();
        if from.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let text = line.trim_end();
        if let Some(json) = text.strip_prefix(PREFIX) {
            return serde_json::from_str(json)
                .map(|main| Some(Line::Main(main)))
                .map_err(io::Error::other);
        }
        if let Some(json) = text.strip_prefix(CALL_PREFIX) {
            return serde_json::from_str(json)
                .map(|call| Some(Line::Call(call)))
                .map_err(io::Error::other);
        }
    }
}

/// The next protocol line, read as `T`; `None` when the pipe has closed.
///
/// # Errors
///
/// The pipe broke, or a protocol line isn't a `T`.
pub fn receive<T: DeserializeOwned>(from: &mut dyn BufRead) -> io::Result<Option<T>> {
    let mut line = String::new();
    loop {
        line.clear();
        if from.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        if let Some(json) = line.trim_end().strip_prefix(PREFIX) {
            return serde_json::from_str(json).map(Some).map_err(io::Error::other);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_crosses_and_a_plugin_s_own_printing_is_skipped() {
        let mut pipe = Vec::new();
        pipe.extend_from_slice(b"a plug-in says hello\n");
        send(
            &mut pipe,
            &Request::SetValue {
                parameter: ParameterId::Number(3),
                value: Normalized::new(0.25),
            },
        )
        .unwrap();
        pipe.extend_from_slice(b"FTS-SANDBOX/ but not quite\n");
        send(&mut pipe, &Request::Changes).unwrap();
        let mut reading = pipe.as_slice();
        assert_eq!(
            receive::<Request>(&mut reading).unwrap(),
            Some(Request::SetValue {
                parameter: ParameterId::Number(3),
                value: Normalized::new(0.25),
            })
        );
        assert_eq!(receive::<Request>(&mut reading).unwrap(), Some(Request::Changes));
        assert_eq!(receive::<Request>(&mut reading).unwrap(), None, "closed");
    }

    #[test]
    fn an_answer_carries_the_host_s_refusal() {
        let mut pipe = Vec::new();
        send(&mut pipe, &Answer::Err(PluginError::NoEditor)).unwrap();
        let answer: Answer = receive(&mut pipe.as_slice()).unwrap().unwrap();
        assert_eq!(answer, Err(PluginError::NoEditor));
    }
}
