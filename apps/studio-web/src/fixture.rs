//! A Drive to show with no server (the harness, the headless checks): the
//! phone's made-up library (studio-ios's `library::MADE_UP`: keyflow's own
//! fixture charts laid out as songs, never anyone's real music), one
//! setlist of them with a made-up lineup, and a share link that opens it.
//! Each song's session has the web engine's fixture tracks (drums, bass,
//! keys, vox: `web/engine/dist/fixture`, served at `engine/media/`), so
//! Session and Mixer show lanes and strips and Full plays something.
//! Made the way Studio writes them: the setlist store over files in memory.

use std::path::Path;

use drive_access::{Level, OrgId, Project, ShareLink, Shared, SharedFile};
use project::ProjectState;
use setlist::SetlistStore as _;
use studio_web_assembly::FakeDrive;
use text_files::{Files as _, MemoryFiles};

/// The songs of the made-up library, each with its chart.
pub const MADE_UP: [(&str, &str); 3] = [
    (
        "Steady Ground",
        include_str!("../../../features/music/keyflow/keyflow-lang/fixtures/charts/steady-ground.kf"),
    ),
    (
        "Paper Boats",
        include_str!("../../../features/music/keyflow/keyflow-lang/fixtures/charts/paper-boats.kf"),
    ),
    (
        "Harbor Lights",
        include_str!("../../../features/music/keyflow/keyflow-lang/fixtures/charts/harbor-lights.kf"),
    ),
];

/// The tracks each made-up song has, and the media each item plays: its
/// `source`, named from the song's folder as the desktop names it.
pub const TRACKS: [(&str, &str); 4] = [
    ("Drums", "Media/drums.wav"),
    ("Bass", "Media/bass.wav"),
    ("Keys", "Media/keys.wav"),
    ("Vox", "Media/vox.wav"),
];

/// The song's reference recording, muted as real sessions keep it: what an
/// app that hears only references plays, for its first [`REFERENCE_TIMES`] x 4 seconds.
const REFERENCE: (&str, &str) = ("Reference", "Media/keys.wav");
const REFERENCE_TIMES: u64 = 8;

/// The made-up setlist's name.
pub const MADE_UP_SET: &str = "Sunday Morning";

/// The made-up org.
pub fn org() -> OrgId {
    OrgId("made-up".into())
}

/// The share link that opens the made-up set (`/s/made-up/sunday-view`).
pub fn share() -> ShareLink {
    ShareLink {
        org: org(),
        token: "sunday-view".into(),
    }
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
    let charted = ProjectState::default()
        .apply_all(&applied.actions)
        .map_err(|why| format!("{title}: {why:?}"))?;
    charted.apply_all(&tracks()).map_err(|why| format!("{title}: {why:?}"))
}

/// The fixture's tracks, each with one 4-second item of its media, and the
/// reference, its item over and over.
fn tracks() -> Vec<project::ProjectAction> {
    use audio_item::AudioItem;
    use item::{ItemAction, ItemId};
    use track::{Track, TrackAction, TrackId};
    TRACKS
        .iter()
        .enumerate()
        .flat_map(|(n, (name, source))| {
            let id = TrackId(1000 + n as u64);
            let item = AudioItem::new(*source).item(ItemId(1000 + n as u64), id, 0.0, 4.0);
            [
                TrackAction::AddTrack {
                    track: Track::new(id, *name),
                }
                .into(),
                ItemAction::AddItem { item }.into(),
            ]
        })
        .chain(reference())
        .collect()
}

/// The reference recording's track, muted.
fn reference() -> Vec<project::ProjectAction> {
    use item::{ItemAction, ItemId};
    let id = track::TrackId(1100);
    let (name, source) = REFERENCE;
    let items = (0..REFERENCE_TIMES).map(|n| {
        let item = audio_item::AudioItem::new(source).item(ItemId(1100 + n), id, n as f64 * 4.0, 4.0);
        ItemAction::AddItem { item }.into()
    });
    std::iter::once(
        track::TrackAction::AddTrack {
            track: track::Track::new(id, name),
        }
        .into(),
    )
    .chain(items)
    .chain(std::iter::once(
        mixer::MixerAction::SetMute {
            id: mixer::StripId::Track(id),
            muted: true,
        }
        .into(),
    ))
    .collect()
}

/// A Drive with nothing on it, and its org: what the page has with nobody
/// signed in.
pub fn nothing() -> (FakeDrive, OrgId) {
    let (drive, org) = (FakeDrive::new(), OrgId("nobody".to_owned()));
    drive.add_org(org.clone());
    (drive, org)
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
        let file = folder.join(format!("{song}.session"));
        let charted = charted(chart, song)?;
        let text = session_text::light_show::choosing(&session_text::to_text(&charted), crate::fixture_show::NAME);
        let show = session_text::light_show::file(&folder, crate::fixture_show::NAME);
        for (file, text) in [(file, text), (show, crate::fixture_show::show(&charted)?)] {
            files.write(&file, &text).map_err(|why| why.to_string())?;
        }
    }
    // In old Studio's form, one song folder a line, as the phone writes it.
    let set: String = std::iter::once(format!("# {MADE_UP_SET}\n\n# Opener\n"))
        .chain(MADE_UP[..2].iter().map(|(song, _)| format!("../Songs/{song}\n")))
        .chain(std::iter::once(format!("\n# Response\n../Songs/{}\n", MADE_UP[2].0)))
        .collect();
    files
        .write(&folders.setlists.join(format!("{MADE_UP_SET}.setlist")), &set)
        .map_err(|why| why.to_string())?;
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
    change(setlist::SetlistAction::SetDetails {
        setlist: id.clone(),
        details,
    })?;
    for (key, name, seat) in [
        ("ava", "Ava Reed", "keys"),
        ("noah", "Noah Park", "vocals"),
        ("mia", "Mia Lane", "guitar"),
    ] {
        let person = people::Person {
            key: people::PersonKey(key.into()),
            name: name.into(),
            seats: vec![people::SeatId(seat.into())],
            contact: String::new(),
            colour: None,
            notes: String::new(),
            account: None,
        };
        change(setlist::SetlistAction::PutPerson { person })?;
    }
    let lineup = setlist::Lineup {
        positions: vec![
            setlist::Position::held("keys", "ava"),
            setlist::Position::held("vocals", "noah"),
            setlist::Position::held("guitar", "mia"),
        ],
        ..setlist::Lineup::default()
    };
    change(setlist::SetlistAction::SetLineup { setlist: id, lineup })?;
    // What the store wrote, put on Drive.
    let drive = FakeDrive::new();
    let org = org();
    drive.add_org(org.clone());
    let mut files = Vec::new();
    for (path, _) in store.files().listed() {
        let (Some(doc), Ok(text)) = (crate::library::doc_path(&path), store.files().read(&path)) else {
            continue;
        };
        files.push(SharedFile {
            part: "set".into(),
            label: MADE_UP_SET.into(),
            path: doc.clone(),
            size: text.len() as u64,
        });
        drive.put(&org, &doc, text.into_bytes());
    }
    store
        .load()
        .setlist_files
        .values()
        .next()
        .and_then(|file| crate::library::doc_path(Path::new(&file.path)))
        .ok_or("the set has a file")?;
    let project = Project {
        id: "sunday-morning".into(),
        name: MADE_UP_SET.into(),
    };
    drive.share(
        share(),
        Shared {
            org,
            project,
            level: Level::View,
            person: None,
            expires: None,
            files,
        },
    );
    Ok(drive)
}

#[cfg(test)]
mod tests {
    use super::*;
    use drive_access::DriveAccess as _;

    #[test]
    fn the_made_up_library_opens_with_its_set_songs_charts_and_team() {
        let drive = drive(20_000).unwrap();
        let library = pollster::block_on(crate::library::open(
            studio_web_assembly::AnyDrive::Fake(drive.clone()),
            org(),
            std::rc::Rc::new(|_| {}),
        ))
        .unwrap();
        let home = crate::library::home(&library.store, launcher_model::date_of(20_000));
        assert_eq!(
            home.setlists.iter().map(|card| card.name.as_str()).collect::<Vec<_>>(),
            [MADE_UP_SET]
        );
        let id = crate::library::setlist_named(&library.store, MADE_UP_SET).unwrap();
        let order = crate::library::running_order(&library.store, &id).unwrap();
        assert_eq!(
            order.songs().iter().map(|row| row.title.as_str()).collect::<Vec<_>>(),
            ["Steady Ground", "Paper Boats", "Harbor Lights"]
        );
        assert_eq!(
            order.teams.iter().flat_map(|row| row.people.clone()).collect::<Vec<_>>(),
            ["Ava Reed", "Noah Park", "Mia Lane"]
        );
        // Sessions come when the set opens.
        assert!(
            crate::library::read_song(&library.store, &order, 0).unwrap().none.is_some(),
            "not fetched yet"
        );
        pollster::block_on(crate::library::fetch_sessions(&library, &order));
        let order = crate::library::running_order(&library.store, &id).unwrap();
        for n in 0..3 {
            let read = crate::library::read_song(&library.store, &order, n).unwrap();
            assert_eq!(read.none, None, "{}", read.sheet.title);
            assert!(
                read.project.tracks.len() >= TRACKS.len(),
                "{}: lanes and strips to show",
                read.sheet.title
            );
            assert!(
                read.length.is_some_and(|length| length > 0.0),
                "{}: how long it plays",
                read.sheet.title
            );
        }
        let shared = pollster::block_on(drive.open_share(&share())).unwrap();
        assert_eq!(crate::library::shared_setlist(&library.store, &shared), Some(id));
    }

    #[test]
    fn a_song_with_a_light_show_reads_once_its_set_is_fetched() {
        let drive = drive(20_000).unwrap();
        let org = org();
        let folder = format!("{}/Songs/Steady Ground", crate::library::STUDIO);
        let session = drive_access::DocPath::new(&format!("{folder}/Steady Ground.session")).unwrap();
        let text = String::from_utf8(pollster::block_on(drive.read(&org, &session)).unwrap()).unwrap();
        drive.put(&org, &session, session_text::light_show::choosing(&text, "Recital").into_bytes());
        let show = drive_access::DocPath::new(&format!("{folder}/Ignition/Recital.ignition")).unwrap();
        drive.put(&org, &show, session_text::to_text(&ProjectState::default()).into_bytes());
        let library = pollster::block_on(crate::library::open(
            studio_web_assembly::AnyDrive::Fake(drive),
            org,
            std::rc::Rc::new(|_| {}),
        ))
        .unwrap();
        let id = crate::library::setlist_named(&library.store, MADE_UP_SET).unwrap();
        let order = crate::library::running_order(&library.store, &id).unwrap();
        pollster::block_on(crate::library::fetch_sessions(&library, &order));
        let order = crate::library::running_order(&library.store, &id).unwrap();
        let read = crate::library::read_song(&library.store, &order, 0).unwrap();
        assert_eq!(read.none, None, "its show is fetched with its session");
    }

    /// The made-up library as files under `$STUDIO_WEB_FIXTURE_OUT`
    /// (`Studio/…`), to seed a Drive node for the browser check
    /// (`tests/web/drive-fixture.sh`).
    #[test]
    #[ignore = "writes files: run by tests/web/drive-fixture.sh"]
    fn write_the_made_up_library_out() {
        let out = std::path::PathBuf::from(std::env::var("STUDIO_WEB_FIXTURE_OUT").expect("STUDIO_WEB_FIXTURE_OUT"));
        let drive = drive(20_000).unwrap();
        let mut folders = vec![drive_access::DocPath::new("Studio").unwrap()];
        while let Some(folder) = folders.pop() {
            for entry in pollster::block_on(drive.list(&org(), Some(&folder))).unwrap().entries {
                if entry.dir {
                    folders.push(entry.path);
                    continue;
                }
                let file = out.join(entry.path.as_str());
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(&file, pollster::block_on(drive.read(&org(), &entry.path)).unwrap()).unwrap();
            }
        }
    }
}
