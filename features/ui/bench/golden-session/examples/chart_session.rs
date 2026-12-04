//! A Keyflow chart laid over an empty song, written as a session to open:
//! its Master Rhythm row (the chart's track, twice a row's height) seen in
//! the arrangement (#1139).
//!
//! `cargo run -p golden-session --example chart_session -- <chart.kf> <folder> [title]`
//!
//! Writes `<folder>/<title>.session`. The chart is only read; nothing is
//! written beside it.

use project::{ProjectAction, ProjectState};

/// How tall the chart's track is: twice the look's row (70 px), its staff
/// in the bottom half and its chords' symbols above.
const CHART_HEIGHT: u32 = 140;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(chart), Some(folder)) = (args.first(), args.get(1)) else {
        eprintln!("chart_session <chart.kf> <folder> [title]");
        std::process::exit(2);
    };
    let path = std::path::Path::new(chart);
    let title = args.get(2).cloned().unwrap_or_else(|| path.file_stem().map_or_else(|| "Chart".into(), |stem| stem.to_string_lossy().into_owned()));
    let text = std::fs::read_to_string(path).unwrap_or_else(|why| {
        eprintln!("{chart}: {why}");
        std::process::exit(1);
    });
    let mut next = 100;
    let mut fresh = || {
        next += 1;
        next
    };
    let applied = chart_apply::apply(&text, &title, &ProjectState::default(), &mut fresh).unwrap_or_else(|why| {
        eprintln!("{chart}: {why}");
        std::process::exit(1);
    });
    let song = ProjectState::default().apply_all(&applied.actions).expect("the song takes its chart");
    // The chart's track (the one its item is on) twice a row's height.
    let taller: Vec<ProjectAction> = song
        .items
        .all()
        .iter()
        .filter(|item| midi_conventions::Role::of(&item.data) == Some(midi_conventions::Role::Chart))
        .map(|item| track::TrackAction::SetHeight { id: item.track, height: Some(CHART_HEIGHT) }.into())
        .collect();
    let song = song.apply_all(&taller).expect("the chart's track taller");
    let folder = std::path::Path::new(folder);
    std::fs::create_dir_all(folder).expect("the session's folder");
    let out = folder.join(format!("{title}.session"));
    std::fs::write(&out, session_text::to_text(&song)).expect("the session");
    println!("{}: {} tracks, {} items, the chart's track {} taller", out.display(), song.tracks.all().len(), song.items.all().len(), taller.len());
}
