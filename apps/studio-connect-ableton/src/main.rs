//! `studio-connect-ableton [--uninstall] [--to <User Library>] [--no-pause]`:
//! Studio Link into every Ableton Live User Library here (see the lib).
//! Double-clicked, it waits for Enter before its window closes.

use std::{path::PathBuf, process::ExitCode, time::SystemTime};

use studio_connect_ableton::{Home, Library, NEXT, System, install, libraries, stamp, uninstall};

const USAGE: &str = "studio-connect-ableton [--uninstall] [--to <User Library folder>] [--no-pause]";

fn main() -> ExitCode {
    // First, so everything after it is traced.
    let _telemetry = match telemetry::setup::init(env!("CARGO_PKG_NAME")) {
        Ok(telemetry) => telemetry,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pause = !args.iter().any(|arg| matches!(arg.as_str(), "--no-pause" | "--help" | "-h"));
    let done = run(&args);
    if let Err(why) = &done {
        eprintln!("\nStudio Link: {why}");
    }
    if pause {
        println!("\nPress Enter to close.");
        let _ = std::io::stdin().read_line(&mut String::new());
    }
    if done.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn run(args: &[String]) -> Result<(), String> {
    let (mut removing, mut to) = (false, None);
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--uninstall" => removing = true,
            "--to" => to = Some(PathBuf::from(words.next().ok_or(USAGE)?)),
            "--no-pause" => {}
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => return Err(format!("{other}? {USAGE}")),
        }
    }
    let home = this_home()?;
    let found = match to {
        Some(path) => vec![Library { path, lives: Vec::new() }],
        None => libraries(&home),
    };
    let now = stamp(
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs()),
    );
    for library in &found {
        let lives = if library.lives.is_empty() {
            String::new()
        } else {
            format!(" ({})", library.lives.join(", "))
        };
        println!("User Library: {}{lives}", library.path.display());
        let failed = |why: std::io::Error| format!("{}: {why}", library.path.display());
        if removing {
            match uninstall(&library.path, &now).map_err(failed)? {
                Some(done) => println!("  removed Studio Link (kept in {})", done.kept.unwrap_or_default().display()),
                None => println!("  Studio Link wasn't there"),
            }
        } else {
            let done = install(&library.path, &now).map_err(failed)?;
            println!("  installed: {}", done.script.display());
            if let Some(kept) = &done.kept {
                println!("  the earlier install is kept in {}", kept.display());
            }
            if done.carried_settings {
                println!("  where Studio is was carried over from it");
            }
        }
    }
    if removing {
        println!("\nRestart Live; the Control Surface slot that had Studio Link will be empty.");
    } else {
        println!("\n{NEXT}");
    }
    Ok(())
}

fn this_home() -> Result<Home, String> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    if cfg!(windows) {
        let home = var("USERPROFILE").ok_or("no %USERPROFILE%: run it as yourself")?;
        Ok(Home {
            system: System::Windows,
            home,
            app_data: var("APPDATA"),
        })
    } else {
        let home = var("HOME").ok_or("no $HOME: run it as yourself")?;
        Ok(Home {
            system: System::Mac,
            home,
            app_data: None,
        })
    }
}
