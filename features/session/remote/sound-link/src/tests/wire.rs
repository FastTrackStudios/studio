use std::{future::Future, pin::pin, task::Poll};

use sound_stream::StreamError;
use tokio::io::AsyncWriteExt;

use crate::{LinkError, wire::Messages};

fn message(body: &[u8]) -> Vec<u8> {
    [&(body.len() as u32).to_le_bytes(), body].concat()
}

#[tokio::test]
async fn a_wait_given_up_at_any_byte_loses_nothing() {
    let sent = [message(b"the first of them"), message(b""), message(b"the last")].concat();
    let (mut home, away) = tokio::io::duplex(1);
    let mut messages = Messages::new(away);
    let mut heard = Vec::new();
    for byte in sent {
        home.write_all(&[byte]).await.expect("room for one");
        // Look for one message, and stop waiting as soon as it isn't there.
        let mut wait = pin!(messages.next(100));
        let looked = std::future::poll_fn(|cx| Poll::Ready(wait.as_mut().poll(cx))).await;
        if let Poll::Ready(message) = looked {
            heard.push(message.expect("the line").expect("home").to_vec());
        }
    }
    assert_eq!(heard, [&b"the first of them"[..], b"", b"the last"]);
    drop(home);
    assert_eq!(messages.next(100).await, Ok(None));
}

#[tokio::test]
async fn half_a_message_and_one_too_long_are_refused() {
    let (mut home, away) = tokio::io::duplex(100);
    home.write_all(&message(b"half")[..6]).await.expect("room");
    drop(home);
    assert!(matches!(Messages::new(away).next(100).await, Err(LinkError::Dropped { .. })));

    let (mut home, away) = tokio::io::duplex(100);
    home.write_all(&101u32.to_le_bytes()).await.expect("room");
    assert_eq!(Messages::new(away).next(100).await, Err(LinkError::Garbled(StreamError::Garbled)));
}
