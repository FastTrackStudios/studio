//! A Drive to show with no server (the harness, the headless checks): the
//! phone's made-up library (studio-ios's `library::MADE_UP`: keyflow's own
//! fixture charts laid out as songs, never anyone's real music), one
//! setlist of them with a made-up lineup, and a share link that opens it.
//! Made the way Studio writes them: the setlist store over files in memory.

use std::path::Path;

use drive_access::{Level, OrgId, Project, ShareLink, Shared, SharedFile};
use project::ProjectState;
use setlist::SetlistStore as _;
use studio_web_assembly::{FakeDrive, Files as _, MemoryFiles};

/// The songs of the made-up library, each with its chart.
pub const MADE_UP: [(&str, &str); 3] = [
    ("Steady Ground", include_str!("../../../features/music/keyflow/keyflow-lang/fixtures/charts/steady-ground.kf")),
    ("Paper Boats", include_str!("../../../features/music/keyflow/keyflow-lang/fixtures/charts/paper-boats.kf")),
    ("Harbor Lights", include_str!("../../../features/music/keyflow/keyflow-lang/fixtures/charts/harbor-lights.kf")),
];

/// The made-up setlist's name.
pub const MADE_UP_SET: &str = "Sunday Morning";

/// The made-up org.
pub fn org() -> OrgId {
    OrgId("made-up".into())
}

/// The share link that opens the made-up set (`/s/made-up/sunday-view`).
pub fn share() -> ShareLink {
    ShareLink { org: org(), token: "sunday-view".into() }
}

/// A song whose chart is `text`, laid out as a project (studio-ios's `library::charted`).
///
/// # Errors
///
/// The chart doesn't lay out (the words).
pub fn charted(text: &str, title: &str) -> Result<ProjectState, String> {
    let mut next = 0_u64;
    let mut fresh = || {
        next += 1;
        next
    };
    let applied = chart_apply::apply(text, title, &ProjectState::default(), &mut fresh).map_err(|why| format!("{title}: {why:?}"))?;
    ProjectState::default().apply_all(&applied.actions).map_err(|why| format!("{title}: {why:?}"))
}

/// Drive holding the made-up library; `today` (days since 1970) dates the
/// set five days on.
///
/// # Errors
///
/// A chart didn't lay out, or the store refused the set's details.
pub fn drive(today: i64) -> Result<FakeDrive, String> {
    let folders = crate::library::folders();
    let files = MemoryFiles::default();
    for (song, chart) in MADE_UP {
        let folder = folders.songs.join(song);
        let file = crate::library::session_file(&folder).ok_or("a song folder has a name")?;
        files.write(&file, &session_text::to_text(&charted(chart, song)?)).map_err(|why| why.to_string())?;
    }
    // In old Studio's form, one song folder a line, as the phone writes it.
    let set: String = std::iter::once(format!("# {MADE_UP_SET}\n\n# Opener\n"))
        .chain(MADE_UP[..2].iter().map(|(song, _)| format!("../Songs/{song}\n")))
        .chain(std::iter::once(format!("\n# Response\n../Songs/{}\n", MADE_UP[2].0)))
        .collect();
    files.write(&folders.setlists.join(format!("{MADE_UP_SET}.setlist")), &set).map_err(|why| why.to_string())?;
    let store = studio_web_assembly::store(folders.clone(), files);
    let id = crate::library::setlist_named(&store, MADE_UP_SET).ok_or("the made-up setlist didn't read")?;
    let details = setlist::Details {
        kind: setlist::Kind::Service,
        date: Some(launcher_model::date_of(today + 5)),
        starts: Some(setlist::TimeOfDay { hour: 9, minute: 30 }),
        call: Some(setlist::TimeOfDay { hour: 8, minute: 15 }),
        venue: "Chapel".into(),
        notes: "Bring the capo for Paper Boats.".into(),
        ..setlist::Details::default()
    };
    let change = |action| store.execute(action).map_err(|why| why.to_string());
    change(setlist::SetlistAction::SetDetails { setlist: id.clone(), details })?;
    for (key, name, seat) in [("ava", "Ava Reed", "keys"), ("noah", "Noah Park", "vocals"), ("mia", "Mia Lane", "guitar")] {
        let person = people::Person { key: people::PersonKey(key.into()), name: name.into(), seats: vec![people::SeatId(seat.into())], contact: String::new(), colour: None, notes: String::new() };
        change(setlist::SetlistAction::PutPerson { person })?;
    }
    let lineup = setlist::Lineup {
        positions: vec![setlist::Position::held("keys", "ava"), setlist::Position::held("vocals", "noah"), setlist::Position::held("guitar", "mia")],
        ..setlist::Lineup::default()
    };
    change(setlist::SetlistAction::SetLineup { setlist: id, lineup })?;
    // What the store wrote, put on Drive.
    let drive = FakeDrive::new();
    let org = org();
    drive.add_org(org.clone());
    let mut files = Vec::new();
    for (path, _) in store.files().listed() {
        let (Some(doc), Ok(text)) = (crate::library::doc_path(&path), store.files().read(&path)) else { continue };
        files.push(SharedFile { part: "set".into(), label: MADE_UP_SET.into(), path: doc.clone(), size: text.len() as u64 });
        drive.put(&org, &doc, text.into_bytes());
    }
    store.load().setlist_files.values().next().and_then(|file| crate::library::doc_path(Path::new(&file.path))).ok_or("the set has a file")?;
    let project = Project { id: "sunday-morning".into(), name: MADE_UP_SET.into() };
    drive.share(share(), Shared { org, project, level: Level::View, person: None, expires: None, files });
    Ok(drive)
}

#[cfg(test)]
mod tests {
    use super::*;
    use drive_access::DriveAccess as _;

    #[test]
    fn the_made_up_library_opens_with_its_set_songs_charts_and_team() {
        let drive = drive(20_000).unwrap();
        let library = pollster::block_on(crate::library::open(studio_web_assembly::AnyDrive::Fake(drive.clone()), org())).unwrap();
        let home = crate::library::home(&library.store, launcher_model::date_of(20_000));
        assert_eq!(home.setlists.iter().map(|card| card.name.as_str()).collect::<Vec<_>>(), [MADE_UP_SET]);
        let id = crate::library::setlist_named(&library.store, MADE_UP_SET).unwrap();
        let order = crate::library::running_order(&library.store, &id).unwrap();
        assert_eq!(order.songs().iter().map(|row| row.title.as_str()).collect::<Vec<_>>(), ["Steady Ground", "Paper Boats", "Harbor Lights"]);
        assert_eq!(order.teams.iter().flat_map(|row| row.people.clone()).collect::<Vec<_>>(), ["Ava Reed", "Noah Park", "Mia Lane"]);
        // Sessions come when the set opens.
        assert!(crate::library::read_song(&library.store, &order, 0).unwrap().none.is_some(), "not fetched yet");
        pollster::block_on(crate::library::fetch_sessions(&library, &order));
        let order = crate::library::running_order(&library.store, &id).unwrap();
        for n in 0..3 {
            let read = crate::library::read_song(&library.store, &order, n).unwrap();
            assert_eq!(read.none, None, "{}", read.sheet.title);
            assert!(read.length.is_some_and(|length| length > 0.0), "{}: how long it plays", read.sheet.title);
        }
        let shared = pollster::block_on(drive.open_share(&share())).unwrap();
        assert_eq!(crate::library::shared_setlist(&library.store, &shared), Some(id));
    }
}
