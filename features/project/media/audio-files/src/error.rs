//! Why an audio file couldn't be read or written.

#[derive(Debug, thiserror::Error)]
pub enum AudioFileError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("audio probe: {0}")]
    Probe(String),

    #[error("audio decode: {0}")]
    Decode(String),
}
