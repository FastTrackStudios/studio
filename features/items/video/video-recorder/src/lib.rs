//! Recording video into the session: a capture device's frames written to
//! a file on the audio clock, and what the recording leaves behind.
//!
//! The rules are `video_item::recording`'s (pure values): a recording's
//! state ([`RecordState`]), where each captured frame goes in the file
//! ([`video_item::recording::Recording::take`]: the nearest slot on the
//! audio clock, a late frame filling the slots it skipped, an early one
//! dropped), and the item actions a finished recording leaves (the video
//! item, and the audio recorded beside it, linked).
//!
//! Here, the threads. The device calls back on its own capture thread; the
//! callback ([`VideoRecorder::callback`]) only copies the frame and sends
//! it on. A writer thread of the recorder's places each frame and hands it
//! to the file ([`VideoFileWriter`]), so a slow encoder never holds up
//! capture. Stopping flushes what was sent, finishes the file, and gives
//! back the recording that was running. Never on the audio thread.

use std::{
    sync::{Arc, Mutex, PoisonError, mpsc},
    thread::JoinHandle,
};

use video_decoder::writer::{CaptureError, EncodeError, VideoEncoderRef, VideoFileWriter};
use video_device::{CaptureFormat, CapturedFrame, FrameCallback, PixelFormat};
use video_item::{
    RecordAction,
    recording::{Placement, RecordState, Recording},
};

enum Sent {
    Frame {
        nanos: u64,
        pixels: Vec<u8>,
    },
    /// Everything sent before this has been placed: say so.
    Flush(mpsc::Sender<()>),
}

struct Inner {
    state: RecordState,
    writer: Option<Box<dyn VideoFileWriter>>,
    /// Why the file stopped taking frames, if it did.
    failed: Option<EncodeError>,
}

/// A recording's state, its file, and the thread that writes it.
pub struct VideoRecorder {
    encoder: VideoEncoderRef,
    inner: Arc<Mutex<Inner>>,
    sending: mpsc::Sender<Sent>,
    /// Ends by itself once every sender is gone: this recorder's, and the
    /// device's callback once the device lets it go. Not joined: a device
    /// still holding the callback would hold the join up.
    _thread: JoinHandle<()>,
}

impl VideoRecorder {
    /// A recorder writing files through `encoder`, its writer thread started.
    pub fn new(encoder: VideoEncoderRef) -> std::io::Result<VideoRecorder> {
        let inner = Arc::new(Mutex::new(Inner {
            state: RecordState::Idle,
            writer: None,
            failed: None,
        }));
        let (sending, received) = mpsc::channel();
        let thread = {
            let inner = inner.clone();
            std::thread::Builder::new().name("video writer".into()).spawn(move || {
                for sent in received {
                    match sent {
                        Sent::Frame { nanos, pixels } => place(&inner, nanos, &pixels),
                        Sent::Flush(done) => {
                            let _ = done.send(());
                        }
                    }
                }
            })?
        };
        Ok(VideoRecorder {
            encoder,
            inner,
            sending,
            _thread: thread,
        })
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where the recording is.
    pub fn state(&self) -> RecordState {
        self.inner().state.clone()
    }

    /// Why the file stopped taking frames, if it did.
    pub fn failed(&self) -> Option<EncodeError> {
        self.inner().failed.clone()
    }

    /// What the device calls with each frame: a copy sent to the writer.
    pub fn callback(&self) -> Box<dyn FrameCallback> {
        let sending = self.sending.clone();
        Box::new(move |frame: &CapturedFrame<'_>| {
            let _ = sending.send(Sent::Frame {
                nanos: frame.captured_nanos,
                pixels: frame.pixels.to_vec(),
            });
        })
    }

    /// Wait until every frame sent so far is placed.
    fn flush(&self) {
        let (done, wait) = mpsc::channel();
        if self.sending.send(Sent::Flush(done)).is_ok() {
            let _ = wait.recv();
        }
    }

    /// Do `action`. Starting opens the file; stopping flushes, finishes it
    /// and gives back the recording that ran (to finish into items).
    pub fn apply(&self, action: &RecordAction) -> Result<Option<Recording>, CaptureError> {
        if matches!(action, RecordAction::StopVideoCapture) {
            self.flush();
        }
        let mut inner = self.inner();
        let next = inner.state.apply(action).map_err(|error| CaptureError::Record { error })?;
        let mut ran = None;
        match action {
            RecordAction::StartVideoCapture { file, .. } => {
                let RecordState::Armed { format, .. } = &inner.state else {
                    unreachable!("a start is only taken when armed")
                };
                let writer = self
                    .encoder
                    .create(file, format.width, format.height, format.rate)
                    .map_err(|error| CaptureError::Encode { error })?;
                inner.writer = Some(writer);
                inner.failed = None;
            }
            RecordAction::StopVideoCapture => {
                if let RecordState::Recording { recording } = &inner.state {
                    ran = Some(recording.clone());
                }
                if let Some(writer) = inner.writer.take() {
                    writer.finish().map_err(|error| CaptureError::Encode { error })?;
                }
            }
            _ => {}
        }
        inner.state = next;
        Ok(ran)
    }
}

/// One captured frame placed in the file, if a recording runs.
fn place(inner: &Mutex<Inner>, nanos: u64, pixels: &[u8]) {
    let mut inner = inner.lock().unwrap_or_else(PoisonError::into_inner);
    let Inner { state, writer, failed } = &mut *inner;
    let RecordState::Recording { recording } = state else { return };
    let format = recording.format;
    let Placement::Write { repeat, .. } = recording.take(nanos) else {
        return;
    };
    let (Some(file), None) = (writer.as_mut(), failed.as_ref()) else {
        return;
    };
    let written = rgba(format, pixels).and_then(|rgba| file.write(&rgba, repeat));
    if let Err(why) = written {
        *failed = Some(why);
    }
}

/// A captured frame as RGBA rows, if its pixel format is one written yet.
fn rgba(format: CaptureFormat, pixels: &[u8]) -> Result<Vec<u8>, EncodeError> {
    match format.pixels {
        PixelFormat::Rgba8 => Ok(pixels.to_vec()),
        PixelFormat::Bgra8 => Ok(pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|bgra| [bgra[2], bgra[1], bgra[0], bgra[3]])
            .collect()),
        other => Err(EncodeError::NotAvailable {
            why: format!("{other:?} frames aren't converted yet (RGBA and BGRA are)"),
        }),
    }
}

#[cfg(test)]
mod tests;
