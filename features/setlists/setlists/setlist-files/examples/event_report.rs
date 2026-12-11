//! Print a view of an event from a setlists folder, as text:
//!
//! ```sh
//! cargo run -p setlist-files --example event_report -- <setlists folder> <event id> show-order|tech-sheet|teams|schedule [<person key>]
//! ```
//!
//! With no event, lists the events, people and any file that didn't read.

use std::{path::PathBuf, process::ExitCode};

use people::PersonKey;
use setlist::{EventId, EventReport};
use setlist_files::{FolderStore, Folders};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(folder) = args.first() else {
        eprintln!("usage: event_report <setlists folder> [<event id> show-order|tech-sheet|teams|schedule [<person key>]]");
        return ExitCode::FAILURE;
    };
    let store = FolderStore::new(Folders {
        songs: PathBuf::from(folder).join(".no-songs"),
        setlists: PathBuf::from(folder),
    });
    let loaded = store.load();
    let problems: Vec<_> = loaded.problems.iter().filter(|p| !p.path.ends_with(".no-songs")).collect();
    let (Some(event), Some(which)) = (args.get(1), args.get(2)) else {
        for event in loaded.setlists.events() {
            println!("event {}: {} ({} sets)", event.id, event.name, event.setlists().count());
        }
        println!(
            "{} people, {} setlists",
            loaded.setlists.people().count(),
            loaded.setlists.setlists().count()
        );
        for problem in &problems {
            println!("problem: {}:{}:{}: {}", problem.path, problem.line, problem.column, problem.why);
        }
        return ExitCode::SUCCESS;
    };
    let report = match which.as_str() {
        "show-order" => EventReport::ShowOrder,
        "tech-sheet" => EventReport::TechSheet,
        "teams" => EventReport::Teams,
        "schedule" => EventReport::Schedule {
            person: PersonKey(args.get(3).cloned().unwrap_or_default()),
        },
        other => {
            eprintln!("no report `{other}`: show-order, tech-sheet, teams, schedule");
            return ExitCode::FAILURE;
        }
    };
    match event_report::report(&loaded.setlists, &EventId(event.clone()), &report) {
        Ok(made) => {
            print!("{}", made.text());
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}
