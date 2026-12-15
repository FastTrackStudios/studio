//! What the engine and a child say over the child's pipes: small messages,
//! one JSON line each, strictly a request then its answer.
//!
//! Every line the protocol writes starts with [`PREFIX`]; a reader skips
//! any other line, so a plug-in that prints to the child's stdout can't
//! garble a message (it costs a skipped line, nothing more).

use std::{
    io::{self, BufRead, Write},
    path::PathBuf,
};

use parameters::{Normalized, ParameterId};
use plugin_host::{Descriptor, InstanceAction, PluginError, State};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// What starts every protocol line.
pub const PREFIX: &str = "FTS-SANDBOX/1 ";

/// What the engine asks a child. The child hosts one instance; the
/// instance is never named.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Request {
    /// Load `plugin` (its descriptor, with the file it's in) and make the
    /// instance. Always the first request.
    Load { plugin: Descriptor },
    /// The instance as it is (`plugin_host::Instance`).
    Instance,
    /// A lifecycle step (the action's instance is ignored).
    Execute { action: InstanceAction },
    Parameters,
    Value { parameter: ParameterId },
    SetValue { parameter: ParameterId, value: Normalized },
    ValueText { parameter: ParameterId, value: Normalized },
    TextValue { parameter: ParameterId, text: String },
    Changes,
    SaveState,
    LoadState { state: State },
    OpenEditor,
    CloseEditor,
    /// Serve the instance's blocks from the region at `region`, at `rate`
    /// (replacing any region served before). Answers its latency.
    Sound { region: PathBuf, rate: f32 },
    /// Stop serving blocks: the engine dropped the sound.
    Silence,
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
        send(&mut pipe, &Request::SetValue {
            parameter: ParameterId::Number(3),
            value: Normalized::new(0.25),
        })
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
