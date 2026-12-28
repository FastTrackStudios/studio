//! Two machines that both know a code come to know each other.
//!
//! Home opens an endpoint whose key the code is ([`Code::meeting_key`]), for
//! as long as the code is good; the other calls it with its own lasting key
//! and shows that it knows the code. Home then knows the caller's key, for the
//! connection proved it, and tells its own.

use home_machine::{
    code::{Code, MOST_TRIES},
    desk::{hear_said, said},
    machines::shown,
};
use iroh::{Endpoint, EndpointAddr, EndpointId, SecretKey, endpoint::Connection};
use n0_future::time;
use serde::{Deserialize, Serialize};

use crate::{DONE, NOT_LET_IN, PAIRING, PATIENCE, frame};

const MOST_BYTES: usize = 1_024;

#[derive(Serialize, Deserialize)]
struct Hello {
    proof: [u8; 32],
    name: String,
}

#[derive(Serialize, Deserialize)]
struct Welcome {
    key: [u8; 32],
    name: String,
}

/// The other machine: its key and what it calls itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Met {
    pub key: EndpointId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PairError {
    #[error("no computer is waiting for that code: is it still shown there?")]
    NobodyThere,
    #[error("that computer said no: ask it for a new code")]
    Refused,
}

/// Which endpoint `code` names.
#[must_use]
pub fn meeting(code: &Code) -> EndpointId {
    SecretKey::from_bytes(&code.meeting_key()).public()
}

/// At home: wait at `endpoint`, which has the code's own key, for a machine
/// that knows `code`; tell it that this one is `me`, called `name`. None when
/// there have been too many who don't. How long the code is good is the
/// caller's to say, by no longer waiting.
pub async fn wait(endpoint: &Endpoint, code: &Code, me: EndpointId, name: &str) -> Option<Met> {
    let mut tries = 0;
    while tries < MOST_TRIES {
        let connection = endpoint.accept().await?;
        let Ok(connection) = connection.await else { continue };
        let met = time::timeout(PATIENCE, welcome(&connection, code, me, name)).await;
        if let Ok(Some(met)) = met {
            // Theirs to end, once they've read the answer.
            let _: Result<_, _> = time::timeout(PATIENCE, connection.closed()).await;
            return Some(met);
        }
        connection.close(NOT_LET_IN.into(), b"no");
        tries += 1;
        tracing::info!(tries, "someone tried to pair without the code");
    }
    // Closed properly, so the last of them is told so and doesn't wait.
    endpoint.close().await;
    None
}

async fn welcome(connection: &Connection, code: &Code, me: EndpointId, name: &str) -> Option<Met> {
    let caller = connection.remote_id();
    let (mut sending, mut receiving) = connection.accept_bi().await.ok()?;
    let hello: Hello = hear_said(&frame::read(&mut receiving, MOST_BYTES).await?).ok()?;
    if !code.proves(&hello.proof, caller.as_bytes(), meeting(code).as_bytes()) {
        return None;
    }
    let answer = said(&Welcome {
        key: *me.as_bytes(),
        name: name.into(),
    });
    frame::write(&mut sending, &answer).await.then(|| Met {
        key: caller,
        name: shown(&hello.name),
    })
}

/// At the other machine: call the endpoint `code` names, which is at `there`,
/// as this machine (`endpoint`), called `name`.
///
/// # Errors
///
/// [`PairError`], in words for whoever typed the code.
pub async fn call(endpoint: &Endpoint, there: impl Into<EndpointAddr>, code: &Code, name: &str) -> Result<Met, PairError> {
    let connection = time::timeout(PATIENCE * 2, endpoint.connect(there, PAIRING)).await;
    let Ok(Ok(connection)) = connection else {
        return Err(PairError::NobodyThere);
    };
    let hello = said(&Hello {
        proof: code.proof(endpoint.id().as_bytes(), meeting(code).as_bytes()),
        name: name.into(),
    });
    let asked = time::timeout(PATIENCE, async {
        let (mut sending, mut receiving) = connection.open_bi().await.ok()?;
        frame::write(&mut sending, &hello).await.then_some(())?;
        let welcome: Welcome = hear_said(&frame::read(&mut receiving, MOST_BYTES).await?).ok()?;
        Some(Met {
            key: EndpointId::from_bytes(&welcome.key).ok()?,
            name: shown(&welcome.name),
        })
    });
    let met = asked.await.ok().flatten().ok_or(PairError::Refused);
    connection.close(DONE.into(), b"");
    met
}
