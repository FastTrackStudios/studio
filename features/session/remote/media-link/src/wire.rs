//! Messages on a stream: each after its length.

use iroh::endpoint::{RecvStream, SendStream};
use serde::{Serialize, de::DeserializeOwned};

/// The longest message; a recording's bytes aren't one.
const MOST: usize = 1024 * 1024;

/// False when the line has ended.
pub async fn write(stream: &mut SendStream, message: &impl Serialize) -> bool {
    // Plain values: they always serialise.
    let Ok(bytes) = postcard::to_stdvec(message) else { return false };
    let Ok(length) = u32::try_from(bytes.len()) else { return false };
    stream.write_all(&length.to_le_bytes()).await.is_ok() && stream.write_all(&bytes).await.is_ok()
}

/// The next message; none when there's no more, or one that isn't what's
/// expected.
pub async fn read<T: DeserializeOwned>(stream: &mut RecvStream) -> Option<T> {
    let mut length = [0; 4];
    stream.read_exact(&mut length).await.ok()?;
    let length = u32::from_le_bytes(length) as usize;
    if length > MOST {
        return None;
    }
    let mut bytes = vec![0; length];
    stream.read_exact(&mut bytes).await.ok()?;
    postcard::from_bytes(&bytes).ok()
}
