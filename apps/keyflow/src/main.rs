//! `keyflow`: the chart app (docs/apps.md, "Keyflow"), in a window.
//!
//! ```text
//! keyflow [<chart.kf | folder>…]
//! ```
//!
//! Each argument is a chart, or a folder whose `.kf` charts Home lists; the
//! first chart named opens. Edits are written back to the chart's file as
//! they're made. With none named, `KEYFLOW_CHARTS` (paths, `:` between, as
//! `just keyflow-dev` gives them under dx). `KEYFLOW_CONTROL` names the window's control socket
//! (`shot <path.png>`) and its command socket, else `keyflow-<pid>`.
//!
//! ```text
//! keyflow do <command…>
//! ```
//!
//! An agent's command to the running window (`do <action>`, `key <name>`,
//! `actions`, `state`, `text`: `keyflow_pages::remote`).

mod remote;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use dioxus::prelude::*;
use keyflow_pages::chart::OpenChart;
use keyflow_pages::state::Entry;
use keyflow_pages::window::KeyflowWindow;

fn main() -> ExitCode {
    // First, so everything after it is traced.
    let _telemetry = match telemetry::setup::init(env!("CARGO_PKG_NAME")) {
        Ok(telemetry) => telemetry,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    let words: Vec<String> = std::env::args().skip(1).collect();
    if words.first().is_some_and(|first| first == "do") {
        return remote::send(&words[1..]);
    }
    let mut asked: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if asked.is_empty()
        && let Some(charts) = std::env::var_os("KEYFLOW_CHARTS")
    {
        asked = std::env::split_paths(&charts).collect();
    }
    let (library, open) = library(&asked);
    let control = std::env::var("KEYFLOW_CONTROL").unwrap_or_else(|_| format!("keyflow-{}", std::process::id()));
    *LAUNCH.lock().expect("main sets it before the window opens") = Some((library, open, control.clone()));
    tracing::info!(keyflow.control = %app_shell_native::shot::socket_path(&control).display(), "keyflow: window");
    let config = app_shell_native::Config {
        title: "Keyflow".into(),
        size: (1440.0, 900.0),
        app_id: Some("app.fasttrackstudio.keyflow".into()),
        control: Some(control),
        top_bar: app_frame_strip(),
        lights_left: 7.0,
        ..app_shell_native::Config::default()
    };
    app_shell_native::launch(window, popout, config);
    ExitCode::SUCCESS
}

/// The title strip's height: the family's (a Mac's own title bar).
fn app_frame_strip() -> f64 {
    28.0
}

/// What the window opens with: the library, the chart to open, its control name.
type Launch = (Vec<Entry>, Option<Entry>, String);

/// What `main` hands the window app-shell builds (its root takes no
/// arguments). A plain static, not a thread-local: dx's hot-patches link
/// this binary's code as a shared object, where a thread-local can't be
/// reached (`R_X86_64_TPOFF32`).
// layout:allow(static) the library and the chart to open, handed from `main` to the window, taken once
static LAUNCH: std::sync::Mutex<Option<Launch>> = std::sync::Mutex::new(None);

/// The charts `asked` names: each file, and each folder's `.kf` files in
/// name order. The first file named is the one to open.
fn library(asked: &[PathBuf]) -> (Vec<Entry>, Option<Entry>) {
    let mut library = Vec::new();
    let mut open = None;
    for path in asked {
        if path.is_dir() {
            let mut charts: Vec<PathBuf> = std::fs::read_dir(path)
                .into_iter()
                .flatten()
                .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                .filter(|path| path.extension().is_some_and(|ext| ext == "kf"))
                .collect();
            charts.sort();
            library.extend(charts.iter().filter_map(|chart| entry(chart)));
        } else if let Some(chart) = entry(path) {
            open.get_or_insert_with(|| chart.clone());
            library.push(chart);
        }
    }
    // A chart named and in a folder named: once.
    let mut seen = std::collections::HashSet::new();
    library.retain(|entry: &Entry| seen.insert(std::fs::canonicalize(&entry.from).unwrap_or_else(|_| PathBuf::from(&entry.from))));
    (library, open)
}

fn entry(path: &Path) -> Option<Entry> {
    match std::fs::read_to_string(path) {
        Ok(text) => Some(Entry {
            title: title_of(&text).unwrap_or_else(|| path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()),
            from: path.display().to_string(),
            text,
        }),
        Err(why) => {
            tracing::warn!(keyflow.path = %path.display(), %why, "keyflow: a chart that doesn't read");
            None
        }
    }
}

/// A chart's title: its first line, before the artist (` - `) and a subtitle (` (`).
fn title_of(text: &str) -> Option<String> {
    let first = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with(';') && !line.starts_with("---"))?;
    let title = first.split(" - ").next()?.split(" (").next()?.trim();
    (!title.is_empty()).then(|| title.to_owned())
}

/// The main window: Keyflow's, saving each edit to the chart's file.
fn window() -> Element {
    let (library, open, control) = use_hook(|| LAUNCH.lock().expect("no one holds it while the window opens").take().unwrap_or_default());
    // An agent's commands, run on the window's state once it's there.
    let mut state = use_signal(|| None::<keyflow_pages::state::Keyflow>);
    let commands = use_coroutine(move |mut asked: UnboundedReceiver<remote::Asked>| async move {
        use futures_util::StreamExt;
        while let Some(remote::Asked { line, reply }) = asked.next().await {
            let answer = match *state.peek() {
                Some(keyflow) => keyflow.command(&line),
                None => Err("the window isn't ready".to_owned()),
            };
            // A caller gone before its answer: nothing to tell.
            let _ = reply.send(answer);
        }
    });
    use_hook(move || remote::serve(&control, commands.tx()));
    let froms: Vec<(String, String)> = library.iter().map(|entry| (entry.title.clone(), entry.from.clone())).collect();
    let saved = EventHandler::new(move |chart: OpenChart| {
        // The file the chart came from, by its title: Home's charts are files.
        if let Some((_, from)) = froms.iter().find(|(title, _)| *title == chart.title)
            && let Err(why) = std::fs::write(from, &chart.text)
        {
            tracing::warn!(keyflow.path = %from, %why, "keyflow: the chart wasn't saved");
        }
    });
    rsx! {
        KeyflowWindow { title: "Keyflow", library, open, saved, ready: move |keyflow| state.set(Some(keyflow)) }
    }
}

fn popout(_: app_shell::WindowId) -> Element {
    rsx! {}
}
