//! Read a REAPER project from stdin and emit a Studio project on stdout.
//! Keep the original project intact. Write beside it for relative media
//! references, or supply absolute paths in the input stream. Pass --original
//! for a comparison copy with the source plug-ins intact.
use std::io::{Read, Write};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text)?;
    let file = rpp::parse_project_text(&text)?;
    let mut args = std::env::args_os().skip(1);
    let imported = match (args.next(), args.next()) {
        (None, None) => rpp_to_project::open_with_studio_eq(&file),
        (Some(flag), None) if flag == "--original" => rpp_to_project::open(&file),
        _ => return Err("usage: studio_eq_project [--original]".into()),
    };
    for note in &imported.not_carried {
        eprintln!("{note}");
    }
    let state = project::ProjectState::default()
        .apply_all(&imported.actions)
        .map_err(|_| "invalid project actions")?;
    let payload = serde_json::to_vec(&state)?;
    // Exercise the same load path as a Studio project opened from disk.
    let saved: project::ProjectState = serde_json::from_slice(&payload)?;
    let restored = project::ProjectState::default()
        .apply_all(&saved.building_actions())
        .map_err(|_| "invalid saved project")?;
    if restored.effects != state.effects || restored.automation != state.automation {
        return Err("saved effects or automation changed during reload".into());
    }
    std::io::stdout().lock().write_all(&payload)?;
    Ok(())
}
