//! A song with another mixed into it, sorted out into a new folder:
//!
//! ```text
//! cargo run -p session-history --example sort-out -- <song> <new folder> [older.session]
//! ```
//!
//! The song is only read, and mustn't be open. With an older text of it, says
//! in how many places the sorted one differs.

use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut paths = std::env::args_os().skip(1).map(PathBuf::from);
    let (Some(song), Some(to), text, None) = (paths.next(), paths.next(), paths.next(), paths.next()) else {
        return Err("sort-out <song> <new folder> [older.session]".into());
    };
    println!("{}", session_history::sort_out(&song, &to, text.as_deref())?);
    Ok(())
}
