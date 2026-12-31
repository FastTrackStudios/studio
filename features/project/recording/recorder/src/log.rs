//! What a recording is, kept beside its files while it runs: which track
//! each file is, the passes, and the MIDI, which is in no file. Stopped as
//! usual, it goes when the takes are in the song ([`crate::Done::placed`]).
//! After a crash it's how they get there ([`left_over`]).
//!
//! A line of JSON for what the recording is of, then one each time the
//! files are brought up to date, with what's new. A last line cut short is
//! left out: the one before it is what the files hold.

use std::{
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use crate::{
    Done, Recorded, StopContext, place,
    writer::{Files, Run, Sink, WriteFailed, Written},
};

/// The log's file name in the recording's folder, with a number after it
/// when one is there already.
const NAME: &str = ".session-recording";

/// What's new since the line before.
#[derive(serde::Serialize, serde::Deserialize)]
struct Line {
    /// The passes from the `from`th on, in place of any there.
    from: usize,
    passes: Vec<Run>,
    midi: Vec<(i64, u16, [u8; 3])>,
    dropped: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    gaps: Vec<(u64, u64)>,
    /// Frames of every file whole on disk.
    whole: u64,
}

/// The log of a recording under way.
pub(crate) struct Log {
    pub path: PathBuf,
    to: Box<dyn Sink>,
    passes: usize,
    midi: usize,
    gaps: usize,
}

impl Log {
    /// A log in `folder`, its song's, of a recording of `recorded`.
    pub fn begin(files: &dyn Files, folder: &Path, recorded: &Recorded) -> io::Result<Log> {
        let path = (0..)
            .map(|n| match n {
                0 => folder.join(NAME),
                n => folder.join(format!("{NAME}-{n}")),
            })
            .find(|path| !files.exists(path))
            .expect("some number is free");
        let mut to = files.create(&path)?;
        serde_json::to_writer(&mut to, recorded)?;
        to.write_all(b"\n")?;
        to.flush()?;
        Ok(Log {
            path,
            to,
            passes: 0,
            midi: 0,
            gaps: 0,
        })
    }

    /// What `written` has that the log doesn't, `whole` frames of it in the files.
    pub fn note(&mut self, written: &Written, whole: u64) -> io::Result<()> {
        // The last pass noted may have grown since.
        let from = self.passes.saturating_sub(1);
        let line = Line {
            from,
            passes: written.passes[from..].to_vec(),
            midi: written.midi[self.midi..].to_vec(),
            dropped: written.dropped,
            gaps: written.gaps[self.gaps..].to_vec(),
            whole,
        };
        serde_json::to_writer(&mut self.to, &line)?;
        self.to.write_all(b"\n")?;
        self.to.flush()?;
        self.gaps = written.gaps.len();
        (self.passes, self.midi) = (written.passes.len(), written.midi.len());
        Ok(())
    }
}

/// A recording that never stopped: the program ended while it ran.
#[derive(Debug, Clone, PartialEq)]
pub struct LeftOver {
    pub(crate) recorded: Recorded,
    pub(crate) written: Written,
    pub(crate) whole: u64,
}

/// The recordings of the song in `folder` that never stopped, first to
/// last. Ask while none runs there: one under way has a log too.
pub fn left_over(folder: &Path) -> Vec<LeftOver> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut logs: Vec<PathBuf> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.file_name().is_some_and(|name| name.to_string_lossy().starts_with(NAME)))
        .collect();
    logs.sort();
    logs.iter()
        .filter_map(|log| {
            let text = std::fs::read_to_string(log)
                .inspect_err(|why| tracing::warn!(%why, log = %log.display(), "a recording's log doesn't read"))
                .ok()?;
            let found = read(&text, log);
            if found.is_none() {
                tracing::warn!(log = %log.display(), "a recording's log says nothing of what it was");
            }
            found
        })
        .collect()
}

fn read(text: &str, log: &Path) -> Option<LeftOver> {
    let mut lines = text.lines();
    let mut recorded: Recorded = serde_json::from_str(lines.next()?).ok()?;
    recorded.folder = match recorded.elsewhere.take() {
        Some(folder) => folder,
        None => log.parent()?.to_path_buf(),
    };
    recorded.log = Some(log.to_path_buf());
    let mut written = Written::default();
    let mut whole = 0;
    for line in lines.map_while(|line| serde_json::from_str::<Line>(line).ok()) {
        written.passes.truncate(line.from);
        written.passes.extend(line.passes);
        written.midi.extend(line.midi);
        written.dropped = line.dropped;
        written.gaps.extend(line.gaps);
        whole = line.whole;
    }
    if written.passes.iter().map(|run| run.frames).sum::<u64>() > whole {
        let failed = WriteFailed {
            path: log.display().to_string(),
            why: "the files stop before the recording did".into(),
        };
        written.failed = Some((failed, whole));
    }
    Some(LeftOver { recorded, written, whole })
}

impl LeftOver {
    /// Its takes, placed as its stop would have placed them (the
    /// compensation it was started with, not the context's). With a file
    /// that isn't there (not arrived yet, on a synced drive), nothing is
    /// placed and its log stays: all of it goes in at once, when it can.
    pub fn place(self, context: StopContext<'_>) -> Option<Done> {
        let folder = &self.recorded.folder;
        if let Some((_, file)) = self.recorded.audio.iter().find(|(_, file)| !folder.join(file).exists()) {
            tracing::warn!(folder = %folder.display(), file, "a recording cut short has a file that isn't here: its takes wait for it");
            return None;
        }
        for (_, file) in &self.recorded.audio {
            let path = folder.join(file);
            if Path::new(file).file_name() != Some(file.as_ref()) || path.is_symlink() {
                tracing::warn!(file, "unexpected recording path in recovery log");
                return None;
            }
            if let Err(why) = audio_files::wave::recover_take(&path, self.whole, self.recorded.rate) {
                tracing::warn!(%why,file,"recording header could not be recovered");
                return None;
            }
        }
        let compensation = self.recorded.compensation;
        Some(place(self.written, self.recorded, StopContext { compensation, ..context }))
    }
}

#[test]
fn checkpoints_recover_each_gap_once_even_after_a_torn_line() {
    let dir = tempfile::tempdir().unwrap();
    let recorded = Recorded {
        rate: 48000,
        audio: vec![],
        midi: vec![],
        tracks: vec![],
        compensation: Default::default(),
        elsewhere: None,
        folder: dir.path().into(),
        log: None,
    };
    let mut log = Log::begin(&crate::writer::Disk, dir.path(), &recorded).unwrap();
    let mut written = Written::default();
    written.passes.push(Run { at: 0, frames: 200 });
    log.note(&written, 200).unwrap();
    for at in [200, 400] {
        written.gaps.push((at, 50));
        written.dropped += 50;
        written.passes[0].frames += 200;
        log.note(&written, at + 200).unwrap();
    }
    let mut text = std::fs::read_to_string(&log.path).unwrap();
    text.push_str("{\"gaps\":[[600,");
    assert_eq!(read(&text, &log.path).unwrap().written, written);
}
