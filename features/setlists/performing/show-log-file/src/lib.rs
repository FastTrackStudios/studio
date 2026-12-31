//! A show log's file. [`ShowLogFile::say`] hands a line over and never
//! waits: a disk that's too slow loses lines, which are counted and written
//! as [`Kind::Lost`] once it keeps up. A thread of its own writes them, at
//! once, so a program that ends leaves every line it was handed; and puts
//! them on the disk every few seconds, so a power cut costs no more than
//! those.
#![forbid(unsafe_code)]

use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use show_log::{HEADER, Kind, Line, ReadBack, ShowLogError, read_lines, write_line};

/// Lines that wait for the disk before any is lost: minutes of a show.
const WAITING: usize = 4_096;

/// How much of a show a power cut may cost.
const ON_DISK_EVERY: Duration = Duration::from_secs(3);

fn refused(path: &Path, why: &std::io::Error) -> ShowLogError {
    ShowLogError::File {
        path: path.display().to_string(),
        why: why.to_string(),
    }
}

/// What the writer is handed.
#[derive(Debug)]
enum Handed {
    Line(Line),
    /// Answered once every line before it is in the file.
    Asked(SyncSender<()>),
}

/// A log being written. Dropped, what it was handed is written and on the
/// disk, without an end: the show was cut off.
#[derive(Debug)]
pub struct ShowLogFile {
    path: PathBuf,
    lines: Option<SyncSender<Handed>>,
    writer: Option<JoinHandle<()>>,
    lost: u64,
}

impl ShowLogFile {
    /// A new log in `folder` (made when it isn't there), called `name`, or
    /// `name 2` and on where that's taken: no log is written over.
    ///
    /// # Errors
    /// The folder or the file can't be made.
    pub fn create(folder: &Path, name: &str) -> Result<ShowLogFile, ShowLogError> {
        std::fs::create_dir_all(folder).map_err(|why| refused(folder, &why))?;
        let (path, mut file) = (1..)
            .map(|number| match number {
                1 => folder.join(format!("{name}.showlog")),
                number => folder.join(format!("{name} {number}.showlog")),
            })
            .find_map(|path| match File::create_new(&path) {
                Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => None,
                made => Some(made.map(|file| (path.clone(), file)).map_err(|why| refused(&path, &why))),
            })
            .expect("some number isn't taken")?;
        writeln!(file, "{HEADER}").map_err(|why| refused(&path, &why))?;
        let (lines, handed) = sync_channel(WAITING);
        let to = path.clone();
        let writer = std::thread::Builder::new()
            .name("show log".into())
            .spawn(move || write(file, &to, &handed))
            .map_err(|why| refused(&path, &why))?;
        Ok(ShowLogFile {
            path,
            lines: Some(lines),
            writer: Some(writer),
            lost: 0,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `line` handed over; it never waits.
    pub fn say(&mut self, line: Line) {
        let Some(lines) = &self.lines else { return };
        if self.lost > 0 {
            let lost = Line {
                kind: Kind::Lost { lines: self.lost },
                ..line
            };
            if lines.try_send(Handed::Line(lost)).is_err() {
                self.lost += 1;
                return;
            }
            self.lost = 0;
        }
        if let Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) = lines.try_send(Handed::Line(line)) {
            self.lost += 1;
        }
    }

    /// The log ended at `frame` and `wall`: every line of it on the disk.
    pub fn end(mut self, frame: u64, wall: i64) {
        if let Some(lines) = self.lines.take() {
            // Waits for the writer: the last line is never one lost. A
            // writer that's gone has said why.
            let _ = lines.send(Handed::Line(Line {
                frame,
                wall,
                kind: Kind::End,
            }));
        }
    }

    /// Wait till every line handed over is in the file, at most this long:
    /// it reads whole then. False when it isn't yet.
    pub fn catch_up(&self, at_most: Duration) -> bool {
        let (answer, answered) = sync_channel(1);
        let asked = self
            .lines
            .as_ref()
            .is_some_and(|lines| lines.try_send(Handed::Asked(answer)).is_ok());
        asked && answered.recv_timeout(at_most).is_ok()
    }
}

impl Drop for ShowLogFile {
    fn drop(&mut self) {
        self.lines.take();
        if let Some(writer) = self.writer.take() {
            // Its panic was reported on its own thread.
            let _ = writer.join();
        }
    }
}

/// `handed` lines written to `file` till nobody hands any more.
fn write(mut file: File, path: &Path, handed: &Receiver<Handed>) {
    let mut on_disk = Instant::now();
    let mut unsaved = false;
    let mut failed = false;
    let mut said = |what: &str, done: std::io::Result<()>| {
        if let Err(why) = done
            && !std::mem::replace(&mut failed, true)
        {
            tracing::error!(%why, path = %path.display(), "the show log couldn't be {what}");
        }
    };
    loop {
        match handed.recv_timeout(ON_DISK_EVERY) {
            Ok(first) => {
                let (mut text, mut asked) = (String::new(), Vec::new());
                for next in std::iter::once(first).chain(handed.try_iter()) {
                    match next {
                        Handed::Line(line) => {
                            text += &write_line(&line);
                            text.push('\n');
                        }
                        Handed::Asked(answer) => asked.push(answer),
                    }
                }
                said("written", file.write_all(text.as_bytes()));
                unsaved = true;
                for answer in asked {
                    // Whoever asked may have stopped waiting.
                    let _ = answer.try_send(());
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if unsaved && on_disk.elapsed() >= ON_DISK_EVERY {
            said("put on the disk", file.sync_data());
            on_disk = Instant::now();
            unsaved = false;
        }
    }
    said("put on the disk", file.sync_all());
}

/// The log at `path`, up to its last whole line.
///
/// # Errors
/// It can't be read, or isn't a show log.
pub fn read(path: &Path) -> Result<ReadBack, ShowLogError> {
    let bytes = std::fs::read(path).map_err(|why| refused(path, &why))?;
    // A power cut can leave half a letter at the end.
    read_lines(&String::from_utf8_lossy(&bytes)).ok_or_else(|| ShowLogError::File {
        path: path.display().to_string(),
        why: "it isn't a show log".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(frame: u64) -> Line {
        Line {
            frame,
            wall: 5,
            kind: Kind::ShowMode { on: true },
        }
    }

    #[test]
    fn a_log_ended_is_whole_on_the_disk() {
        let folder = tempfile::tempdir().unwrap();
        let mut log = ShowLogFile::create(&folder.path().join("Logs"), "Friday").unwrap();
        let path = log.path().to_owned();
        assert!(path.ends_with("Logs/Friday.showlog"));
        (0..1_000).for_each(|frame| log.say(line(frame)));
        log.end(1_000, 6);
        let read = read(&path).unwrap();
        assert_eq!(read.lines.len(), 1_001);
        assert_eq!(read.lines[1_000].kind, Kind::End);
        assert_eq!(read.truncated_at, None);
    }

    #[test]
    fn a_log_let_go_keeps_every_line_and_has_no_end() {
        let folder = tempfile::tempdir().unwrap();
        let mut log = ShowLogFile::create(folder.path(), "Friday").unwrap();
        let path = log.path().to_owned();
        log.say(line(1));
        drop(log);
        assert_eq!(read(&path).unwrap().lines, [line(1)]);
    }

    #[test]
    fn no_log_is_written_over() {
        let folder = tempfile::tempdir().unwrap();
        let first = ShowLogFile::create(folder.path(), "Friday").unwrap();
        let second = ShowLogFile::create(folder.path(), "Friday").unwrap();
        assert_ne!(first.path(), second.path());
        assert!(second.path().ends_with("Friday 2.showlog"));
    }

    /// A disk that takes nothing: no writer reads the lines.
    #[test]
    fn lines_the_disk_is_too_slow_for_are_counted() {
        let (lines, handed) = sync_channel(2);
        let mut log = ShowLogFile {
            path: PathBuf::new(),
            lines: Some(lines),
            writer: None,
            lost: 0,
        };
        (0..5).for_each(|frame| log.say(line(frame)));
        let lines = || {
            let line = |handed| match handed {
                Handed::Line(line) => line,
                Handed::Asked(_) => panic!("nobody asked"),
            };
            handed.try_iter().map(line).collect::<Vec<_>>()
        };
        assert_eq!(lines(), [line(0), line(1)]);
        log.say(line(9));
        let lost = Line {
            kind: Kind::Lost { lines: 3 },
            ..line(9)
        };
        assert_eq!(lines(), [lost, line(9)]);
    }

    #[test]
    fn a_folder_that_cant_be_made_is_refused_by_name() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a file");
        std::fs::write(&file, "x").unwrap();
        let refused = ShowLogFile::create(&file.join("Logs"), "Friday").unwrap_err();
        assert!(matches!(refused, ShowLogError::File { .. }), "{refused:?}");
        assert!(matches!(read(&file), Err(ShowLogError::File { .. })));
    }
}
