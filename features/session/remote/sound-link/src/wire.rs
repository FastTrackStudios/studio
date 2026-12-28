//! Messages on a QUIC stream: each after its length.

use tokio::io::{AsyncRead, AsyncReadExt};

use crate::LinkError;

/// Bytes a length is.
pub const LENGTH: usize = 4;

/// The messages that come down `stream`.
pub struct Messages<S> {
    stream: S,
    /// The one coming in, its length first, and how much of it is here.
    bytes: Vec<u8>,
    here: usize,
}

impl<S: AsyncRead + Unpin> Messages<S> {
    pub fn new(stream: S) -> Messages<S> {
        Messages {
            stream,
            bytes: Vec::new(),
            here: 0,
        }
    }

    /// The next message; none when the other end has finished. One longer
    /// than `most` is refused before it's read.
    ///
    /// Whoever waits for this may stop waiting at any time, as a `select!`
    /// does: what has come of a message is kept for the next call.
    pub async fn next(&mut self, most: usize) -> Result<Option<&[u8]>, LinkError> {
        loop {
            let whole = match self.bytes[..self.here].first_chunk::<LENGTH>() {
                None => LENGTH,
                Some(length) => {
                    let length = u32::from_le_bytes(*length) as usize;
                    if length > most {
                        return Err(sound_stream::StreamError::Garbled.into());
                    }
                    LENGTH + length
                }
            };
            if self.here >= LENGTH && self.here == whole {
                self.here = 0;
                return Ok(Some(&self.bytes[LENGTH..whole]));
            }
            if self.bytes.len() < whole {
                self.bytes.resize(whole, 0);
            }
            match self.stream.read(&mut self.bytes[self.here..whole]).await {
                Ok(0) if self.here == 0 => return Ok(None),
                Ok(0) => return Err(dropped("it stopped in the middle of a message")),
                Ok(more) => self.here += more,
                Err(why) => return Err(dropped(why)),
            }
        }
    }
}

pub fn dropped(why: impl std::fmt::Display) -> LinkError {
    LinkError::Dropped { why: why.to_string() }
}
