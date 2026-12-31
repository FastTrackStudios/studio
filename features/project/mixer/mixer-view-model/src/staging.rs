//! The list that brings a strip's track, or all those selected with it, to
//! a loudness by their trims or their faders. The engine measures and
//! moves them, as one step.

use gain_staging::{MatchLoudness, Target, Where};
use mixer::MixerAction;
use track::TrackId;

use crate::Edit;
use crate::inserts::Ask;
use crate::list::Row;

/// The loudnesses offered, LUFS: room for a loud mix, and a hotter feed.
const OFFERED: [f64; 2] = [-23.0, -18.0];

/// A read-only post-fader report on a selection, or the master's locked faders.
#[must_use]
pub fn report(tracks: impl IntoIterator<Item = TrackId>, label: &str) -> Option<Row<Ask>> {
    let tracks: std::collections::BTreeSet<_> = tracks.into_iter().collect();
    (!tracks.is_empty()).then(|| Row::Pick {
        label: label.into(),
        checked: false,
        edit: Ask::Stage(MatchLoudness {
            tracks,
            span: None,
            target: Target::default(),
            control: Where::Fader,
            together: false,
            dry_run: true,
        }),
    })
}

/// What `track`'s strip offers, with these tracks `picked`.
#[must_use]
pub fn menu(track: TrackId, picked: &[TrackId], locked: bool) -> Vec<Row<Ask>> {
    let tracks: std::collections::BTreeSet<TrackId> = crate::output::chosen(track, picked).into_iter().collect();
    let rows = |together: bool| {
        let tracks = tracks.clone();
        [("Trim", Where::Trim), ("Fader", Where::Fader)]
            .into_iter()
            .flat_map(move |(name, control)| {
                let tracks = tracks.clone();
                OFFERED.map(move |lufs| {
                    let wanted = MatchLoudness {
                        tracks: tracks.clone(),
                        span: None,
                        target: Target { lufs, ..Target::default() },
                        control,
                        together,
                        dry_run: false,
                    };
                    Row::Pick {
                        label: format!("{name} to {lufs:.0} LUFS"),
                        checked: false,
                        edit: Ask::Stage(wanted),
                    }
                })
            })
    };
    let mut list = vec![Row::Pick {
        label: "Live meter…".into(),
        checked: false,
        edit: Ask::Meter(track),
    }];
    if tracks.len() > 1 {
        list.extend(report(tracks.iter().copied(), "Analyse selected levels…"));
        list.push(Row::Heading(format!("Each of {} tracks", tracks.len())));
        list.extend(rows(false));
        list.push(Row::Heading("Together, their balance kept".into()));
        list.extend(rows(true));
    } else {
        list.push(Row::Pick {
            label: if locked {
                "Check loudest 3 s…"
            } else {
                "Loudest 3 s to -23 LUFS…"
            }
            .into(),
            checked: false,
            edit: Ask::Stage(MatchLoudness {
                tracks: tracks.clone(),
                control: Where::LockShortTerm,
                target: Target::default(),
                together: false,
                dry_run: true,
                span: None,
            }),
        });
        if locked {
            list.push(Row::Pick {
                label: "Unlock fader".into(),
                checked: false,
                edit: Ask::Edit(Edit::Project(
                    MixerAction::SetVolumeLocked {
                        id: mixer::StripId::Track(track),
                        locked: false,
                    }
                    .into(),
                )),
            });
        }
        list.extend(rows(false).filter(|row| !locked || !matches!(row,Row::Pick{edit:Ask::Stage(w),..} if w.control==Where::Fader)));
    }
    list
}

/// `track` as what the mix is compared with, ticked while it is; picked
/// again, the song's own reference is.
#[must_use]
pub fn reference(track: TrackId, chosen: Option<TrackId>) -> Row<Ask> {
    let checked = chosen == Some(track);
    Row::Pick {
        label: "Reference".into(),
        checked,
        edit: compare((!checked).then_some(track)),
    }
}

fn compare(track: Option<TrackId>) -> Ask {
    Ask::Edit(Edit::Project(MixerAction::SetReference { track }.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(rows: Vec<Row<Ask>>) -> Vec<MatchLoudness> {
        rows.into_iter()
            .filter_map(|row| {
                if let Row::Pick {
                    edit: Ask::Stage(wanted), ..
                } = row
                {
                    Some(wanted)
                } else {
                    None
                }
            })
            .collect()
    }

    #[test]
    fn a_strip_is_staged_alone_or_with_those_selected_with_it() {
        let alone = asked(menu(TrackId(1), &[TrackId(2), TrackId(3)], false));
        assert!(
            alone
                .iter()
                .all(|wanted| wanted.tracks.iter().eq(&[TrackId(1)]) && !wanted.together),
            "{alone:?}"
        );
        assert_eq!(alone.len(), 5);
        assert_eq!(alone[0].control, Where::LockShortTerm);
        assert_eq!(alone[0].target.lufs, -23.);
        assert!(asked(menu(TrackId(1), &[], true)).iter().all(|w| w.control != Where::Fader));
        let picked = asked(menu(TrackId(2), &[TrackId(2), TrackId(3)], false));
        assert!(picked.iter().all(|wanted| wanted.tracks.len() == 2 && wanted.check().is_ok()));
        assert_eq!(picked.iter().filter(|wanted| wanted.together).count(), 4);
    }

    #[test]
    fn a_track_is_made_the_reference_and_taken_off_again() {
        let picked = |chosen| match reference(TrackId(2), chosen) {
            Row::Pick { checked, edit, .. } => (checked, edit),
            other => panic!("{other:?}"),
        };
        assert_eq!(picked(None), (false, compare(Some(TrackId(2)))));
        assert_eq!(picked(Some(TrackId(5))), (false, compare(Some(TrackId(2)))));
        assert_eq!(picked(Some(TrackId(2))), (true, compare(None)));
    }
}

#[test]
fn the_selection_has_a_read_only_level_report() {
    let ids = [TrackId(1), TrackId(2)];
    let rows = menu(ids[0], &ids, false);
    assert!(rows.iter().any(|row|matches!(row,Row::Pick{edit:Ask::Stage(wanted),..} if wanted.dry_run && wanted.control==Where::Fader && wanted.tracks.len()==2)));
}

#[test]
fn the_meter_stays_on_the_clicked_strip_even_in_a_selection() {
    let ids = [TrackId(1), TrackId(2)];
    for locked in [false, true] {
        assert!(
            menu(ids[1], &ids, locked)
                .iter()
                .any(|row| matches!(row,Row::Pick{edit:Ask::Meter(track),..} if *track==ids[1]))
        );
    }
}
