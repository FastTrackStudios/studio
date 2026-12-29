//! "Are you there?": whether a machine this one knows can be opened now, and
//! word to it that the account's devices have changed.
//!
//! Asked of the machine itself, so nobody else learns who is awake. One that
//! doesn't know the caller doesn't answer.

use iroh::{Endpoint, EndpointAddr, endpoint::Connection};
use n0_future::time;

use crate::{DONE, HELLO, NOT_LET_IN, frame};

/// How long a machine has to answer before it counts as away.
const ANSWERS_IN: std::time::Duration = std::time::Duration::from_secs(5);

const THERE: &[u8] = b"there?";
const LOOK_AGAIN: &[u8] = b"look again";
const HERE: &[u8] = b"here";
const MOST_BYTES: usize = 32;

/// Whether the machine at `there` is up and knows this one (`endpoint`). With
/// `look_again` it's also to ask the account server for its devices, for
/// one was put on or taken off.
pub async fn call(endpoint: &Endpoint, there: impl Into<EndpointAddr>, look_again: bool) -> bool {
    let asked = time::timeout(ANSWERS_IN, async {
        let connection = endpoint.connect(there, HELLO).await.ok()?;
        let (mut sending, mut receiving) = connection.open_bi().await.ok()?;
        let asks = if look_again { LOOK_AGAIN } else { THERE };
        frame::write(&mut sending, asks).await.then_some(())?;
        let here = frame::read(&mut receiving, MOST_BYTES).await? == HERE;
        connection.close(DONE.into(), b"");
        Some(here)
    });
    asked.await.ok().flatten().unwrap_or(false)
}

/// At home, to one who asks for [`HELLO`]: whether it's to look again.
pub async fn answer(connection: Connection, known: bool) -> bool {
    if !known {
        connection.close(NOT_LET_IN.into(), b"not known here");
        return false;
    }
    let told = time::timeout(ANSWERS_IN, async {
        let (mut sending, mut receiving) = connection.accept_bi().await.ok()?;
        let asks = frame::read(&mut receiving, MOST_BYTES).await?;
        frame::write(&mut sending, HERE).await.then_some(())?;
        // Theirs to end, once they've read it.
        connection.closed().await;
        Some(asks == LOOK_AGAIN)
    });
    told.await.ok().flatten().unwrap_or(false)
}
