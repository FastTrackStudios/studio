//! A track takes its colour from its name, by the golden template's rules:
//! renamed "Drums", it's the template's drums colour; a track that lands
//! inside a coloured template folder takes the folder's. Only a track whose
//! colour wasn't chosen by hand is recoloured: one with no colour, or with
//! the colour its old name gave it.

use mixer::MixerAction;
use project::{ProjectAction, ProjectState};
use track::TrackId;
use track_template::TrackTemplate;

/// The colour a track called `name` takes from `template`, if any.
pub fn colour_of(template: &TrackTemplate, name: &str) -> Option<u32> {
    let path = template.find(name)?;
    path.iter()
        .rev()
        .find_map(|key| template.tracks.get(key.0 as usize).and_then(|track| track.look.color))
}

/// Every track's name, to compare with after a change.
pub fn names(state: &ProjectState) -> Vec<(TrackId, String)> {
    state.tracks.all().iter().map(|track| (track.id, track.name.clone())).collect()
}

/// The golden template, read once.
// layout:allow(static) the built-in template, read once and never changed
static GOLDEN: std::sync::LazyLock<Option<TrackTemplate>> = std::sync::LazyLock::new(|| golden_template::golden().template().ok());

/// The template a song goes by: what colours a renamed track. None: it
/// goes by none.
pub fn template_of(song: &ProjectState) -> Option<TrackTemplate> {
    match &song.song_tracks {
        project::SongTracks::Golden => GOLDEN.clone(),
        project::SongTracks::Plain => None,
        project::SongTracks::Own(template) => Some((**template).clone()),
    }
}

/// Append automatic colours before committing a rename or batch. A peer
/// receiving it cannot tell a rename from an undo to an uncoloured track.
pub fn follow_renames(state: &ProjectState, actions: &mut Vec<ProjectAction>) {
    if actions
        .iter()
        .any(|action| matches!(action, ProjectAction::Track(track::TrackAction::RenameTrack { .. })))
        && let Ok(after) = state.apply_all(actions)
        && let Some(template) = template_of(state)
    {
        actions.extend(recolour(&names(state), &after, &template, false));
    }
}

/// The colours tracks renamed since `before` take from `template` (and,
/// with `new_too`, tracks new since then with no colour): one `set_color`
/// each that changes something.
pub fn recolour(before: &[(TrackId, String)], state: &ProjectState, template: &TrackTemplate, new_too: bool) -> Vec<ProjectAction> {
    state
        .tracks
        .all()
        .iter()
        .filter_map(|track| {
            let now = state.mixer.look(track.id).color;
            let Some((_, old)) = before.iter().find(|(id, _)| *id == track.id) else {
                // New since: coloured by its name, unless it came with a colour.
                let color = colour_of(template, &track.name);
                return (new_too && now.is_none() && color.is_some())
                    .then_some(ProjectAction::Mixer(MixerAction::SetColor { id: track.id, color }));
            };
            if *old == track.name {
                return None;
            }
            // Chosen by hand: neither none nor what the old name gave.
            if now.is_some() && now != colour_of(template, old) {
                return None;
            }
            let color = colour_of(template, &track.name);
            (color.is_some() && color != now).then_some(ProjectAction::Mixer(MixerAction::SetColor { id: track.id, color }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use track::{Track, TrackAction};

    fn template() -> TrackTemplate {
        golden_template::golden().template().expect("the golden template")
    }

    #[test]
    fn instrument_families_match_by_folder_and_by_name() {
        use color_palette::instruments as family;

        let template = template();
        for (folder, color, names) in [
            (
                "Drums",
                family::DRUMS,
                &["Kick", "Snare", "OH", "Hi Hat", "Sub Kick", "Toms", "Rooms"][..],
            ),
            (
                "Bass",
                family::BASS,
                &["Bass DI", "Bass Amp", "Bass Guitar", "Synth Bass", "Upright Bass"][..],
            ),
            (
                "Percussion",
                family::PERCUSSION,
                &["Shaker", "Tambourine", "Cowbell", "Triangle"][..],
            ),
            ("Guitars", family::GUITARS, &["Electric GTR", "Electric Guitar"][..]),
            ("Keys", family::KEYS, &["Rhodes", "Organ", "Harpsichord"][..]),
            ("Synths", family::SYNTHS, &["Pad", "Arp", "Lead synth"][..]),
        ] {
            for name in core::iter::once(&folder).chain(names) {
                assert_eq!(colour_of(&template, name), Some(color.to_hex()), "{name}");
            }
            for track in &template.tracks {
                let mut root = track;
                let mut acoustic = false;
                while let Some(parent) = root.parent {
                    acoustic |= root.name == "Acoustic";
                    root = &template.tracks[parent.0 as usize];
                }
                if root.name == folder {
                    let expected = if acoustic { family::ACOUSTIC_GUITARS } else { color };
                    assert_eq!(track.look.color, Some(expected.to_hex()), "{}", track.name);
                }
            }
        }
        assert_eq!(colour_of(&template, "Acoustic Guitar"), Some(family::ACOUSTIC_GUITARS.to_hex()));
        for (name, color) in [
            ("DRUM BUS", family::DRUMS),
            ("PERC BUS", family::PERCUSSION),
            ("BASS BUS", family::BASS),
            ("GUITAR BUS", family::GUITARS),
            ("ELECTRIC BUS", family::GUITARS),
            ("ACOUSTIC BUS", family::ACOUSTIC_GUITARS),
            ("KEYS BUS", family::KEYS),
            ("Percussion", family::PERCUSSION),
        ] {
            let mut matches = template.tracks.iter().filter(|track| track.name == name).peekable();
            assert!(matches.peek().is_some(), "{name}");
            assert!(matches.all(|track| track.look.color == Some(color.to_hex())), "{name}");
        }
    }

    #[test]
    fn a_track_renamed_after_an_instrument_takes_its_colour() {
        let template = template();
        let drums = colour_of(&template, "Kick").expect("the template colours a kick");
        let state = ProjectState::from_parts([Track::new(TrackId(1), "Track 1")], []);
        let before = names(&state);
        let renamed = state
            .apply(&ProjectAction::Track(TrackAction::RenameTrack {
                id: TrackId(1),
                name: "Kick".into(),
            }))
            .unwrap();
        assert_eq!(
            recolour(&before, &renamed, &template, false),
            [ProjectAction::Mixer(MixerAction::SetColor {
                id: TrackId(1),
                color: Some(drums)
            })]
        );
        assert!(
            recolour(&names(&renamed), &renamed, &template, false).is_empty(),
            "nothing renamed since: nothing to do"
        );
    }

    #[test]
    fn a_new_track_named_after_an_instrument_is_coloured_and_one_named_nothing_isnt() {
        let template = template();
        let state = ProjectState::from_parts([Track::new(TrackId(1), "Snare"), Track::new(TrackId(2), "Track 2")], []);
        let snare = colour_of(&template, "Snare");
        assert_eq!(
            recolour(&[], &state, &template, true),
            [ProjectAction::Mixer(MixerAction::SetColor {
                id: TrackId(1),
                color: snare
            })]
        );
        assert!(
            recolour(&[], &state, &template, false).is_empty(),
            "renames only: a session opened isn't recoloured"
        );
    }

    #[test]
    fn a_colour_chosen_by_hand_is_kept() {
        let template = template();
        let state = ProjectState::from_parts([Track::new(TrackId(1), "Track 1")], [])
            .apply(&ProjectAction::Mixer(MixerAction::SetColor {
                id: TrackId(1),
                color: Some(0x123456),
            }))
            .unwrap();
        let before = names(&state);
        let renamed = state
            .apply(&ProjectAction::Track(TrackAction::RenameTrack {
                id: TrackId(1),
                name: "Kick".into(),
            }))
            .unwrap();
        assert!(recolour(&before, &renamed, &template, false).is_empty());
        let _ = renamed.building_actions();
    }

    #[test]
    fn a_rename_is_coloured_by_the_template_the_song_goes_by() {
        let own = {
            let mut track = track_template::TemplateTrack::new("Kick");
            track.look.color = Some(0x00_11_22);
            TrackTemplate {
                name: "Mine".into(),
                tracks: vec![track],
                metadata: Vec::new(),
            }
        };
        let renamed = |song: &ProjectState| {
            let mut actions = vec![ProjectAction::Track(TrackAction::RenameTrack {
                id: TrackId(1),
                name: "Kick".into(),
            })];
            follow_renames(song, &mut actions);
            song.apply_all(&actions).unwrap().mixer.look(TrackId(1)).color
        };
        let song = ProjectState::from_parts([Track::new(TrackId(1), "Track 1")], []);
        assert_eq!(
            renamed(&song),
            colour_of(&template(), "Kick"),
            "the golden template's until one is chosen"
        );
        let choose = |action: project::SongTracksAction| song.apply(&action.into()).unwrap();
        assert_eq!(
            renamed(&choose(project::SongTracksAction::UseTemplate { template: Box::new(own) })),
            Some(0x00_11_22)
        );
        assert_eq!(renamed(&choose(project::SongTracksAction::UseNoTemplate)), None);
    }
}
