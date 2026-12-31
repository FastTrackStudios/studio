//! The window's command socket, and `keyflow do`: an agent's line (see
//! `keyflow_pages::remote`) sent to the running window, its reply back.
//!
//! The socket is `$XDG_RUNTIME_DIR/keyflow/<control>.sock` (this user's
//! alone), one line a connection, the reply then the connection closed.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

use dioxus::prelude::*;

/// A line from the socket, and where its reply goes.
pub struct Asked {
    pub line: String,
    pub reply: std::sync::mpsc::Sender<Result<String, String>>,
}

/// Where the window named `control` listens.
pub fn socket(control: &str) -> PathBuf {
    folder().join(format!("{control}.sock"))
}

fn folder() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("keyflow")
}

/// Listen on `control`'s socket, each line handed to `to` (the window).
pub fn serve(control: &str, to: UnboundedSender<Asked>) {
    let path = socket(control);
    if let Some(parent) = path.parent()
        && let Err(why) = private_folder(parent)
    {
        tracing::warn!(keyflow.socket = %path.display(), %why, "keyflow: no command socket");
        return;
    }
    // A socket left by a window that's gone: this window's now.
    let _ = std::fs::remove_file(&path); // none there is fine
    let listener = match UnixListener::bind(&path) {
        Ok(listener) => listener,
        Err(why) => {
            tracing::warn!(keyflow.socket = %path.display(), %why, "keyflow: no command socket");
            return;
        }
    };
    tracing::info!(keyflow.socket = %path.display(), "keyflow: commands");
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            answer(stream, &to);
        }
    });
}

/// `folder` made if it isn't there, and this user's alone; one of another
/// user's is refused, for its owner alone sets a folder's mode.
fn private_folder(folder: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::create_dir_all(folder)?;
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))
}

fn answer(stream: UnixStream, to: &UnboundedSender<Asked>) {
    let mut line = String::new();
    let mut reader = BufReader::new(&stream);
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let (reply, replied) = std::sync::mpsc::channel();
    let answer = if to
        .unbounded_send(Asked {
            line: line.trim().to_owned(),
            reply,
        })
        .is_err()
    {
        Err("the window is closing".to_owned())
    } else {
        replied
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap_or_else(|_| Err("the window didn't answer".to_owned()))
    };
    let text = match answer {
        Ok(text) => format!("{text}\n"),
        Err(why) => format!("error: {why}\n"),
    };
    let mut stream = &stream;
    // A caller gone before its reply: nothing to tell.
    let _ = stream.write_all(text.as_bytes());
}

/// `keyflow do <words…>`: the words as one line to the running window
/// (`KEYFLOW_CONTROL`'s, else the newest), its reply printed.
pub fn send(words: &[String]) -> std::process::ExitCode {
    let path = match std::env::var("KEYFLOW_CONTROL") {
        Ok(control) => socket(&control),
        Err(_) => match newest() {
            Some(path) => path,
            None => {
                eprintln!("keyflow: no window is running");
                return std::process::ExitCode::FAILURE;
            }
        },
    };
    let line = words.join(" ");
    let result = UnixStream::connect(&path).and_then(|mut stream| {
        stream.write_all(format!("{line}\n").as_bytes())?;
        let mut reply = String::new();
        std::io::Read::read_to_string(&mut stream, &mut reply)?;
        Ok(reply)
    });
    match result {
        Ok(reply) if reply.starts_with("error: ") => {
            eprint!("{reply}");
            std::process::ExitCode::FAILURE
        }
        Ok(reply) => {
            print!("{reply}");
            std::process::ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("keyflow: {} doesn't answer: {why}", path.display());
            std::process::ExitCode::FAILURE
        }
    }
}

/// The most recently made window socket.
fn newest() -> Option<PathBuf> {
    std::fs::read_dir(folder())
        .ok()?
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "sock"))
        .max_by_key(|entry| entry.metadata().and_then(|meta| meta.modified()).ok())
        .map(|entry| entry.path())
}
