//! A [`Streaming`] for tests: the songs it's made with, a quality it keeps
//! (proxies until set), stems once asked, and prepare by
//! [`check_prepare`], a song's own folder giving that song with nothing
//! made. It keeps the same promises as a real device
//! (`media-streaming-conformance`).

use std::sync::{Mutex, PoisonError};

use media_streaming::{Hearing, Prepare, Prepared, SongStream, StreamQuality, Streaming, StreamingError, check_prepare};

/// The fake.
pub struct FakeStreaming {
    songs: Vec<SongStream>,
    state: Mutex<(StreamQuality, Hearing)>,
}

impl FakeStreaming {
    pub fn new(songs: Vec<SongStream>) -> FakeStreaming {
        FakeStreaming {
            songs,
            state: Mutex::default(),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, (StreamQuality, Hearing)> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Streaming for FakeStreaming {
    fn streams(&self, song: Option<String>, top: Option<u32>) -> Vec<SongStream> {
        self.songs
            .iter()
            .filter(|stream| song.as_ref().is_none_or(|song| *song == stream.song))
            .map(|stream| stream.clone().top(top))
            .collect()
    }

    fn quality(&self) -> StreamQuality {
        self.state().0
    }

    fn set_quality(&self, quality: StreamQuality) -> StreamQuality {
        self.state().0 = quality;
        quality
    }

    fn load_multitracks(&self) -> Hearing {
        let mut state = self.state();
        state.1 = Hearing {
            stems: true,
            referenced: false,
        };
        state.1
    }

    fn prepare(&self, prepare: Prepare) -> Result<Vec<Prepared>, StreamingError> {
        check_prepare(&prepare)?;
        let song = self
            .songs
            .iter()
            .find(|song| song.folder == prepare.path)
            .ok_or(StreamingError::NotASong { path: prepare.path })?;
        Ok(vec![Prepared {
            title: song.song.clone(),
            folder: song.folder.clone(),
            proxies_made: 0,
            proxies_current: song.files() as u32,
            peaks_made: 0,
            peaks_current: song.files() as u32,
            reference: None,
            failed: Vec::new(),
        }])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    media_streaming_conformance::suite!(FakeStreaming::new);
}
