//! My own devices: every one that's signed in with my account is on a list
//! the account server keeps (a name, a kind, a key, a relay and when it was
//! last seen; nothing of what's made on them). Being on it is what lets one
//! into another ([`home_machine::machines::Machines::hear_account`]).
//!
//! A device is put on the list by a person who has just logged in on it
//! ([`Me::introduce`]). From then on it speaks for itself: it signs every
//! request with its own key, and no token is needed or of any use. So it stays
//! on the list when the login has run out, until it's removed, signed out,
//! or its login is ended.
//!
//! No network and no clock here: this makes the requests and reads the
//! answers, the same on a computer, a phone and a page.
#![forbid(unsafe_code)]

pub mod asking;
mod clock;

#[cfg(test)]
mod tests;

pub use clock::Clock;
use home_machine::machines::Listed;
use serde_json::{Value, json};

/// Which app's devices: Session's are on a list of their own.
pub const APP: &str = "session";

/// This device, as the account server knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Me {
    /// The account server, `https://…`: signed too, so what's signed for it
    /// is good nowhere else.
    pub server: String,
    /// The device's public key, 64 lowercase hexadecimal digits.
    pub key: String,
    pub name: String,
    /// `linux`, `macos`, `ios`, `web`…
    pub kind: String,
    pub relay: String,
}

/// Something to ask of the account server: a POST of `body`, as JSON.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    /// Under the server's address.
    pub path: &'static str,
    pub body: Value,
}

/// Signs with the device's own key.
pub type Sign<'a> = &'a dyn Fn(&[u8]) -> [u8; 64];

const INTRODUCE: &str = "/auth/devices/app/introduce";
const LIST: &str = "/auth/devices/app/list";
const REMOVE: &str = "/auth/devices/app/remove";

impl Me {
    /// Put this device on the account's list. Sent with the access token of
    /// a login of the last minutes; one login does it for one key.
    #[must_use]
    pub fn introduce(&self, sign: Sign, at: i64) -> Ask {
        let (name, kind, relay) = (one_line(&self.name), one_line(&self.kind), one_line(&self.relay));
        Ask {
            path: INTRODUCE,
            body: json!({
                "device": {"name": name, "platform": kind, "relay_url": relay},
                "proof": self.proof(sign, INTRODUCE, at, &[&name, &kind, &relay]),
            }),
        }
    }

    /// Which devices there are.
    #[must_use]
    pub fn list(&self, sign: Sign, at: i64) -> Ask {
        Ask {
            path: LIST,
            body: json!({"proof": self.proof(sign, LIST, at, &[])}),
        }
    }

    /// Take the device whose key is `key` off the list: this one too, which
    /// is signing out.
    #[must_use]
    pub fn remove(&self, key: &str, sign: Sign, at: i64) -> Ask {
        let key = one_line(key);
        Ask {
            path: REMOVE,
            body: json!({"key": key, "proof": self.proof(sign, REMOVE, at, &[&key])}),
        }
    }

    /// That this device's key asks for this, now: what's signed names the
    /// server, the call and all it's asked with (`auth-proto`'s
    /// `app_device::signed_text`, line for line).
    fn proof(&self, sign: Sign, path: &str, at: i64, with: &[&str]) -> Value {
        let said = at.to_string();
        let server = self.server.trim_end_matches('/');
        let mut lines = vec!["fts-auth device proof 1", server, path, APP, &self.key, &said];
        lines.extend(with);
        let signature = sign(lines.join("\n").as_bytes());
        let signature: String = signature.iter().map(|byte| format!("{byte:02x}")).collect();
        json!({"app": APP, "key": self.key, "at": at, "signature": signature})
    }
}

/// `text` with nothing in it that would end a line.
fn one_line(text: &str) -> String {
    text.chars().filter(|letter| !letter.is_control()).collect::<String>().trim().into()
}

/// The account's devices, this one among them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Devices {
    pub account: String,
    pub listed: Vec<Listed>,
}

/// Why there's no list.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// Nothing is said about this device: what was known goes on.
    #[error("the account server can't be reached")]
    Unreachable,
    /// The login is too old to put a device on the account, or has done so.
    #[error("log in again to connect this device")]
    LogInAgain,
    /// This device isn't on the account any more.
    #[error("this device was removed from your account")]
    NotOnAccount,
    /// The account takes devices once its person has shown that its mail
    /// address is theirs.
    #[error("confirm your mail address first: your account takes no devices until then")]
    Unconfirmed,
    /// The account server doesn't keep such a list yet.
    #[error("the account server can't connect devices yet")]
    NotThereYet,
    #[error("the account server refused: {why}")]
    Other { why: String },
    /// It never came to asking.
    #[error("{why}")]
    NotAsked { why: String },
}

impl Refused {
    /// The same no, when it was [`Me::introduce`] that asked: that device
    /// was on no account yet.
    #[must_use]
    pub fn at_introduction(self) -> Self {
        match self {
            Self::NotOnAccount => Self::Unconfirmed,
            other => other,
        }
    }
}

/// What the server's answer (its status and JSON; none: nothing came) says.
///
/// # Errors
///
/// [`Refused`].
pub fn answered(answer: Option<(u16, Value)>) -> Result<Devices, Refused> {
    let (status, body) = answer.ok_or(Refused::Unreachable)?;
    match (status, body["code"].as_str()) {
        (200, _) => devices(&body).ok_or_else(|| Refused::Other {
            why: "its answer isn't a list of devices".into(),
        }),
        (_, Some("verification_required")) => Err(Refused::LogInAgain),
        (_, Some("permission_denied")) => Err(Refused::NotOnAccount),
        (404 | 405, _) => Err(Refused::NotThereYet),
        (500.., _) => Err(Refused::Unreachable),
        (_, code) => {
            let said = body["message"].as_str().or(code).unwrap_or("no reason given");
            Err(Refused::Other {
                why: format!("{} ({status})", one_line(said)),
            })
        }
    }
}

/// All or nothing: a list with one that can't be read would take that
/// device's rights away.
fn devices(body: &Value) -> Option<Devices> {
    let one = |device: &Value| {
        let text = |field: &str| device[field].as_str().map(str::to_owned);
        let since: jiff::Timestamp = device["added_at"].as_str()?.parse().ok()?;
        Some(Listed {
            key: text("key")?.to_ascii_lowercase(),
            name: text("name")?,
            kind: text("platform")?,
            since: u64::try_from(since.as_millisecond()).ok()?,
        })
    };
    Some(Devices {
        account: body["account"].as_str()?.into(),
        listed: body["devices"].as_array()?.iter().map(one).collect::<Option<_>>()?,
    })
}
