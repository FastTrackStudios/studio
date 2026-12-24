//! The track templates of the left toolbar (the Organize and Record modes'):
//! each kind of instrument ([`NewTracks`], the REAPER configuration's
//! `FTS_SESSION_CREATE_NEW_*`) as a folder and the tracks in it, made from
//! the golden template's groups, so each comes named, coloured and with
//! the icon the template gives it, and added at the selection as one step.
//!
//! **Where it goes** ([`add`]): the golden template files a drum kit in
//! `Drums`, so a drum kit goes in a `Drums` folder: the one there is beside
//! the first selected track (or the selected folder itself), else a new one
//! made right after the selected track, else at the bottom. The kit's own
//! folder is always new, numbered past one of its name already there
//! (`Drum Kit 2`). What it adds is the new tracks, after what's in the
//! folder it goes in, the kit's folder selected.

use key_bindings::NewTracks;
use project::{ProjectAction, ProjectState};
use timeline::{Pick, TimelineAction};
use track::{TrackAction, TrackId};
use track_template::{Change, Song, TemplateKey, TemplateTrack, TrackTemplate};

use crate::Edit;

/// What a kind of instrument adds: the golden template's folders it goes
/// in, the group that is its own folder (or its one track), and the groups
/// made inside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kit {
    pub tracks: NewTracks,
    /// The golden template's folders it goes in, outermost first: reused
    /// when they're there.
    pub folders: &'static [&'static str],
    /// The golden template's group it is, and the name it's given.
    pub group: &'static str,
    pub name: &'static str,
    /// The golden template's groups inside it (anywhere below `group`), and
    /// the names they're given. None: it's one track.
    pub inside: &'static [(&'static str, &'static str)],
}

/// The kit `tracks` adds.
#[must_use]
pub fn kit(tracks: NewTracks) -> Kit {
    let kit = |folders, group, name, inside| Kit {
        tracks,
        folders,
        group,
        name,
        inside,
    };
    match tracks {
        NewTracks::DrumKit => kit(
            &["Drums"],
            "Drum Kit",
            "Drum Kit",
            &[
                ("Kick", "Kick"),
                ("Snare", "Snare"),
                ("Toms", "Toms"),
                ("Cymbals", "Cymbals"),
                ("Rooms", "Rooms"),
            ],
        ),
        NewTracks::ElectronicDrums => kit(
            &["Drums"],
            "Electronic Kit",
            "Electronic Kit",
            &[("Kick", "Kick"), ("Snare", "Snare")],
        ),
        NewTracks::Percussion => kit(
            &[],
            "Percussion",
            "Percussion",
            &[
                ("Shaker", "Shaker"),
                ("Tambourine", "Tambourine"),
                ("Conga", "Conga"),
                ("Clap", "Clap"),
            ],
        ),
        NewTracks::BassGuitar => kit(&["Bass"], "Guitar", "Bass Guitar", &[]),
        NewTracks::SynthBass => kit(&["Bass"], "Synth", "Synth Bass", &[]),
        NewTracks::ElectricGuitar => kit(&["Guitars"], "Electric", "Electric Guitar", &[]),
        NewTracks::AcousticGuitar => kit(&["Guitars"], "Acoustic", "Acoustic Guitar", &[]),
        NewTracks::Keys => kit(
            &[],
            "Keys",
            "Keys",
            &[("Piano", "Piano"), ("Electric", "Electric Keys"), ("Organ", "Organ")],
        ),
        NewTracks::Synth => kit(&[], "Synths", "Synths", &[("Lead", "Lead"), ("Pad", "Pad"), ("Arp", "Arp")]),
        NewTracks::LeadVocals => kit(&["Vocals"], "Lead", "Lead Vocals", &[]),
        NewTracks::BackgroundVocals => kit(&["Vocals"], "BGVs", "BGVs", &[]),
        NewTracks::OrchestralWoodwinds => kit(
            &["Orchestra"],
            "Woodwinds",
            "Woodwinds",
            &[
                ("Flutes", "Flutes"),
                ("Oboes", "Oboes"),
                ("Clarinets", "Clarinets"),
                ("Bassoons", "Bassoons"),
            ],
        ),
        NewTracks::OrchestralBrass => kit(
            &["Orchestra"],
            "Brass",
            "Brass",
            &[
                ("Trumpets", "Trumpets"),
                ("Horns", "Horns"),
                ("Trombones", "Trombones"),
                ("Tuba", "Tuba"),
            ],
        ),
        NewTracks::OrchestralStrings => kit(
            &["Orchestra"],
            "Strings",
            "Strings",
            &[
                ("First Violin", "Violins I"),
                ("Second Violin", "Violins II"),
                ("Viola", "Violas"),
                ("Cello", "Cellos"),
                ("Contrabass", "Basses"),
            ],
        ),
        NewTracks::OrchestralPercussion => kit(&["Orchestra"], "Percussion", "Orchestral Percussion", &[]),
        NewTracks::Sfx => kit(&[], "SFX", "SFX", &[]),
    }
}

/// Why a kit can't be added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KitError {
    /// The template has no group the kit names.
    NotInTemplate { group: String },
    /// The template made of it can't be added (`track_template::insert`'s refusal).
    Refused { why: String },
}

impl std::fmt::Display for KitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KitError::NotInTemplate { group } => write!(f, "the template has no group {group}"),
            KitError::Refused { why } => write!(f, "the kit can't be added: {why}"),
        }
    }
}

/// The group called `name` among `template`'s top tracks (`parent` none) or
/// `parent`'s children.
fn child(template: &TrackTemplate, parent: Option<TemplateKey>, name: &str) -> Option<TemplateKey> {
    template
        .tracks
        .iter()
        .position(|track| track.parent == parent && track.name == name)
        .map(|at| TemplateKey(at as u32))
}

/// Whether `key` is `of` or inside it.
fn within(template: &TrackTemplate, key: TemplateKey, of: TemplateKey) -> bool {
    let mut at = Some(key);
    while let Some(here) = at {
        if here == of {
            return true;
        }
        at = template.tracks[here.0 as usize].parent;
    }
    false
}

/// A template track as a kit makes it: always a track of its own (a
/// group the golden template files through, like `Violins`, too), feeding
/// its folder (no bus made for it), named `name`.
fn made(from: &TemplateTrack, name: &str, parent: Option<TemplateKey>) -> TemplateTrack {
    TemplateTrack {
        name: name.to_owned(),
        parent,
        transparent: false,
        routes_to: None,
        sends: Vec::new(),
        ..from.clone()
    }
}

/// `kit` as a template of its own, from `golden` (the golden template's
/// groups): its folders, then its own group named `name`, then what's
/// inside it. Folders named in `skip` (outermost first, already in the
/// project) are left out: what follows them goes in at the top.
pub fn template(golden: &TrackTemplate, kit: &Kit, skip: usize, name: &str) -> Result<TrackTemplate, KitError> {
    let missing = |group: &str| KitError::NotInTemplate { group: group.to_owned() };
    let mut tracks: Vec<TemplateTrack> = Vec::new();
    let mut at: Option<TemplateKey> = None;
    let mut parent: Option<TemplateKey> = None;
    for (n, folder) in kit.folders.iter().enumerate() {
        let key = child(golden, at, folder).ok_or_else(|| missing(folder))?;
        at = Some(key);
        if n >= skip {
            tracks.push(made(&golden.tracks[key.0 as usize], folder, parent));
            parent = Some(TemplateKey(tracks.len() as u32 - 1));
        }
    }
    let group = child(golden, at, kit.group).ok_or_else(|| missing(kit.group))?;
    tracks.push(made(&golden.tracks[group.0 as usize], name, parent));
    let own = Some(TemplateKey(tracks.len() as u32 - 1));
    for (inside, named) in kit.inside {
        let key = golden
            .tracks
            .iter()
            .enumerate()
            .position(|(at, track)| track.name == *inside && at != group.0 as usize && within(golden, TemplateKey(at as u32), group))
            .ok_or_else(|| missing(inside))?;
        tracks.push(made(&golden.tracks[key], named, own));
    }
    Ok(TrackTemplate {
        name: kit.name.to_owned(),
        tracks,
        metadata: Vec::new(),
    })
}

/// The name a new folder `name` takes in `parent`: itself, or numbered past
/// what's there (`Drum Kit 2`).
fn free_name(project: &ProjectState, parent: Option<TrackId>, name: &str) -> String {
    let taken = |candidate: &str| {
        project
            .tracks
            .all()
            .iter()
            .any(|track| track.parent == parent && track.name.eq_ignore_ascii_case(candidate))
    };
    if !taken(name) {
        return name.to_owned();
    }
    (2..)
        .map(|n| format!("{name} {n}"))
        .find(|candidate| !taken(candidate))
        .expect("some number is free")
}

/// Where after the last track inside `folder` (or `folder` itself): the
/// place in the list a track joining it goes.
fn after_inside(project: &ProjectState, folder: TrackId) -> usize {
    let tracks = project.tracks.all();
    tracks
        .iter()
        .rposition(|track| project.tracks.is_within(track.id, folder))
        .map_or(tracks.len(), |at| at + 1)
}

/// `kit` added to `project` at the selection (`selected`, in the order it
/// was picked; the first leads), made from `golden`, as one step: the
/// tracks, their colours and icons, each moved to its place, and the kit's
/// folder selected. Refused when the golden template lacks a group the kit
/// names.
pub fn add(project: &ProjectState, golden: &TrackTemplate, selected: &[TrackId], kit: &Kit) -> Result<Vec<Edit>, KitError> {
    // The first selected track still there, in track order.
    let anchor = project.tracks.all().iter().find(|track| selected.contains(&track.id));
    // The folders to go in that are there already: beside the anchor (or
    // the anchor itself), one inside the next.
    let mut parent = anchor.and_then(|track| track.parent);
    let mut reused = 0;
    for folder in kit.folders {
        let found = project
            .tracks
            .all()
            .iter()
            .find(|track| track.parent == parent && track.name.eq_ignore_ascii_case(folder));
        match found {
            Some(track) => {
                parent = Some(track.id);
                reused += 1;
            }
            None => break,
        }
    }
    // Nothing found beside the anchor: try from the top, where the golden
    // template's folders usually are.
    if reused == 0 && anchor.is_some_and(|track| track.parent.is_some()) {
        let mut top = None;
        let mut found = 0;
        for folder in kit.folders {
            match project
                .tracks
                .all()
                .iter()
                .find(|track| track.parent == top && track.name.eq_ignore_ascii_case(folder))
            {
                Some(track) => {
                    top = Some(track.id);
                    found += 1;
                }
                None => break,
            }
        }
        if found > 0 {
            (parent, reused) = (top, found);
        }
    }
    let named = if reused == kit.folders.len() {
        free_name(project, parent, kit.name)
    } else {
        kit.name.to_owned()
    };
    let template = template(golden, kit, reused, &named)?;
    let mut next = project.tracks.all().iter().map(|track| track.id.0).max().unwrap_or(0);
    let mut fresh = || {
        next += 1;
        next
    };
    let song = Song {
        tracks: &project.tracks,
        mixer: &project.mixer,
        routing: &project.routing,
        effects: &project.effects,
    };
    let changes = track_template::insert(&template, song, parent, &mut fresh).map_err(|why| KitError::Refused { why: why.to_string() })?;
    // Where the new tracks go in the list: inside the folder reused, after
    // what's in it; else right after the anchor and what's inside it; else
    // at the bottom, where they're added.
    let place = match (reused, anchor) {
        (0, Some(anchor)) => Some(after_inside(project, anchor.id)),
        (0, None) => None,
        (_, _) => parent.map(|folder| after_inside(project, folder)),
    };
    let added: Vec<(TrackId, Option<TrackId>)> = changes
        .iter()
        .filter_map(|change| match change {
            Change::Track(TrackAction::AddTrack { track }) => Some((track.id, track.parent)),
            _ => None,
        })
        .collect();
    let mut actions: Vec<ProjectAction> = changes
        .into_iter()
        .map(|change| match change {
            Change::Track(action) => ProjectAction::Track(action),
            Change::Mixer(action) => ProjectAction::Mixer(action),
            Change::Routing(action) => ProjectAction::Routing(action),
            Change::Effects(action) => ProjectAction::Effects(action),
            Change::Item(action) => ProjectAction::Item(action),
        })
        .collect();
    if let Some(at) = place.filter(|at| *at < project.tracks.len()) {
        for (n, (id, parent)) in added.iter().enumerate() {
            actions.push(ProjectAction::Track(TrackAction::MoveTrack {
                id: *id,
                to: (at + n) as u32,
                parent: *parent,
            }));
        }
    }
    let own = added.get(kit.folders.len() - reused).map(|(id, _)| *id);
    let mut edits = vec![Edit::Together(actions)];
    edits.extend(own.map(|id| {
        Edit::Timeline(TimelineAction::SelectTracks {
            tracks: vec![id],
            how: Pick::Only,
        })
    }));
    Ok(edits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use track::Track;

    fn golden() -> TrackTemplate {
        golden_template::golden().template().expect("the golden template")
    }

    fn after(project: &ProjectState, edits: &[Edit]) -> ProjectState {
        let Some(Edit::Together(actions)) = edits.first() else {
            panic!("one step first: {edits:?}")
        };
        project.apply_all(actions).expect("the project takes it")
    }

    /// Every track as `(name, its folder's name)`, in order.
    fn shape(project: &ProjectState) -> Vec<(String, Option<String>)> {
        let name = |id: TrackId| project.tracks.get(id).map(|track| track.name.clone());
        project
            .tracks
            .all()
            .iter()
            .map(|track| (track.name.clone(), track.parent.and_then(name)))
            .collect()
    }

    fn pairs(list: &[(&str, Option<&str>)]) -> Vec<(String, Option<String>)> {
        list.iter()
            .map(|(name, folder)| ((*name).to_owned(), folder.map(str::to_owned)))
            .collect()
    }

    #[test]
    fn every_kind_is_made_from_the_golden_template_named_nested_and_coloured() {
        let golden = golden();
        for tracks in NewTracks::ALL {
            let kit = kit(tracks);
            let template = template(&golden, &kit, 0, kit.name).unwrap_or_else(|why| panic!("{}: {why}", tracks.slug()));
            template.check().unwrap_or_else(|why| panic!("{}: {why}", tracks.slug()));
            let own = kit.folders.len();
            assert_eq!(template.tracks[own].name, kit.name);
            assert_eq!(template.tracks.len(), own + 1 + kit.inside.len(), "{}", tracks.slug());
            for (n, track) in template.tracks.iter().enumerate() {
                assert!(
                    track.look.color.is_some(),
                    "{}: {} has the template's colour",
                    tracks.slug(),
                    track.name
                );
                let parent = match n {
                    0 => None,
                    n if n <= own => Some(TemplateKey(n as u32 - 1)),
                    _ => Some(TemplateKey(own as u32)),
                };
                assert_eq!(track.parent, parent, "{}: {}", tracks.slug(), track.name);
            }
        }
    }

    #[test]
    fn each_kinds_tracks_are_the_ones_it_names() {
        let golden = golden();
        let names = |tracks| {
            let kit = kit(tracks);
            template(&golden, &kit, 0, kit.name)
                .unwrap()
                .tracks
                .into_iter()
                .map(|track| track.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(NewTracks::DrumKit),
            ["Drums", "Drum Kit", "Kick", "Snare", "Toms", "Cymbals", "Rooms"]
        );
        assert_eq!(names(NewTracks::ElectronicDrums), ["Drums", "Electronic Kit", "Kick", "Snare"]);
        assert_eq!(
            names(NewTracks::Percussion),
            ["Percussion", "Shaker", "Tambourine", "Conga", "Clap"]
        );
        assert_eq!(names(NewTracks::BassGuitar), ["Bass", "Bass Guitar"]);
        assert_eq!(names(NewTracks::SynthBass), ["Bass", "Synth Bass"]);
        assert_eq!(names(NewTracks::ElectricGuitar), ["Guitars", "Electric Guitar"]);
        assert_eq!(names(NewTracks::AcousticGuitar), ["Guitars", "Acoustic Guitar"]);
        assert_eq!(names(NewTracks::Keys), ["Keys", "Piano", "Electric Keys", "Organ"]);
        assert_eq!(names(NewTracks::Synth), ["Synths", "Lead", "Pad", "Arp"]);
        assert_eq!(names(NewTracks::LeadVocals), ["Vocals", "Lead Vocals"]);
        assert_eq!(names(NewTracks::BackgroundVocals), ["Vocals", "BGVs"]);
        assert_eq!(
            names(NewTracks::OrchestralWoodwinds),
            ["Orchestra", "Woodwinds", "Flutes", "Oboes", "Clarinets", "Bassoons"]
        );
        assert_eq!(
            names(NewTracks::OrchestralBrass),
            ["Orchestra", "Brass", "Trumpets", "Horns", "Trombones", "Tuba"]
        );
        assert_eq!(
            names(NewTracks::OrchestralStrings),
            ["Orchestra", "Strings", "Violins I", "Violins II", "Violas", "Cellos", "Basses"]
        );
        assert_eq!(names(NewTracks::OrchestralPercussion), ["Orchestra", "Orchestral Percussion"]);
        assert_eq!(names(NewTracks::Sfx), ["SFX"]);
    }

    #[test]
    fn a_drum_kit_in_an_empty_song_is_a_drums_folder_holding_the_kit_as_one_step() {
        let song = ProjectState::default();
        let edits = add(&song, &golden(), &[], &kit(NewTracks::DrumKit)).unwrap();
        let made = after(&song, &edits);
        assert_eq!(
            shape(&made),
            pairs(&[
                ("Drums", None),
                ("Drum Kit", Some("Drums")),
                ("Kick", Some("Drum Kit")),
                ("Snare", Some("Drum Kit")),
                ("Toms", Some("Drum Kit")),
                ("Cymbals", Some("Drum Kit")),
                ("Rooms", Some("Drum Kit")),
            ])
        );
        let kick = made.tracks.all().iter().find(|track| track.name == "Kick").unwrap().id;
        assert!(made.mixer.look(kick).color.is_some(), "coloured by the template");
        let kit_folder = made.tracks.all().iter().find(|track| track.name == "Drum Kit").unwrap().id;
        assert_eq!(
            edits.get(1),
            Some(&Edit::Timeline(TimelineAction::SelectTracks {
                tracks: vec![kit_folder],
                how: Pick::Only
            })),
            "the kit's folder selected"
        );
    }

    #[test]
    fn a_second_kit_joins_the_drums_folder_numbered_and_an_electronic_kit_beside_it() {
        let golden = golden();
        let song = ProjectState::default();
        let one = after(&song, &add(&song, &golden, &[], &kit(NewTracks::DrumKit)).unwrap());
        let two = after(&one, &add(&one, &golden, &[], &kit(NewTracks::DrumKit)).unwrap());
        let folders: Vec<(String, Option<String>)> = shape(&two).into_iter().filter(|(name, _)| name.starts_with("Drum")).collect();
        assert_eq!(
            folders,
            pairs(&[("Drums", None), ("Drum Kit", Some("Drums")), ("Drum Kit 2", Some("Drums"))])
        );
        let three = after(&two, &add(&two, &golden, &[], &kit(NewTracks::ElectronicDrums)).unwrap());
        let shaped = shape(&three);
        assert!(
            shaped.contains(&("Electronic Kit".to_owned(), Some("Drums".to_owned()))),
            "{shaped:?}"
        );
        assert_eq!(shaped.iter().filter(|(name, _)| name == "Drums").count(), 1, "one Drums folder");
    }

    #[test]
    fn a_kit_goes_in_right_after_the_selected_track() {
        let song = ProjectState::from_parts([Track::new(TrackId(1), "Click"), Track::new(TrackId(2), "Guide")], []);
        let made = after(&song, &add(&song, &golden(), &[TrackId(1)], &kit(NewTracks::BassGuitar)).unwrap());
        let names: Vec<String> = shape(&made).into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["Click", "Bass", "Bass Guitar", "Guide"]);
    }

    #[test]
    fn a_kit_whose_folder_is_there_goes_in_it_after_what_it_holds() {
        let golden = golden();
        let song = ProjectState::default();
        let bass = after(&song, &add(&song, &golden, &[], &kit(NewTracks::BassGuitar)).unwrap());
        let with_guide = bass
            .apply(&ProjectAction::Track(TrackAction::AddTrack {
                track: Track::new(TrackId(100), "Guide"),
            }))
            .unwrap();
        let guide = TrackId(100);
        let synth = after(
            &with_guide,
            &add(&with_guide, &golden, &[guide], &kit(NewTracks::SynthBass)).unwrap(),
        );
        assert_eq!(
            shape(&synth),
            pairs(&[
                ("Bass", None),
                ("Bass Guitar", Some("Bass")),
                ("Synth Bass", Some("Bass")),
                ("Guide", None)
            ])
        );
    }

    #[test]
    fn a_kit_added_inside_a_folder_finds_its_folder_at_the_top() {
        let golden = golden();
        let song = ProjectState::default();
        let drums = after(&song, &add(&song, &golden, &[], &kit(NewTracks::DrumKit)).unwrap());
        let kick = drums.tracks.all().iter().find(|track| track.name == "Kick").unwrap().id;
        let more = after(&drums, &add(&drums, &golden, &[kick], &kit(NewTracks::ElectronicDrums)).unwrap());
        assert!(shape(&more).contains(&("Electronic Kit".to_owned(), Some("Drums".to_owned()))));
    }

    #[test]
    fn undone_the_whole_kit_goes() {
        let song = ProjectState::from_parts([Track::new(TrackId(1), "Click")], []);
        let edits = add(&song, &golden(), &[], &kit(NewTracks::OrchestralStrings)).unwrap();
        let Edit::Together(actions) = &edits[0] else { panic!("one step") };
        assert!(actions.iter().all(|action| matches!(
            action,
            ProjectAction::Track(_) | ProjectAction::Mixer(_) | ProjectAction::Routing(_) | ProjectAction::Effects(_)
        )));
        assert_eq!(after(&song, &edits).tracks.len(), 1 + 7);
    }
}
