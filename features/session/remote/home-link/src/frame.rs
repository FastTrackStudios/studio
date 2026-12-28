//! Messages on a stream: each after its length.

use iroh::endpoint::{RecvStream, SendStream};

/// False when the line has ended.
pub async fn write(stream: &mut SendStream, bytes: &[u8]) -> bool {
    let Ok(length) = u32::try_from(bytes.len()) else { return false };
    let mut whole = Vec::with_capacity(4 + bytes.len());
    whole.extend(length.to_le_bytes());
    whole.extend(bytes);
    stream.write_all(&whole).await.is_ok()
}

/// The next message; none when there's no more, or one longer than `most`.
pub async fn read(stream: &mut RecvStream, most: usize) -> Option<Vec<u8>> {
    let mut length = [0; 4];
    stream.read_exact(&mut length).await.ok()?;
    let length = u32::from_le_bytes(length) as usize;
    if length > most {
        return None;
    }
    let mut bytes = vec![0; length];
    stream.read_exact(&mut bytes).await.ok()?;
    Some(bytes)
}
