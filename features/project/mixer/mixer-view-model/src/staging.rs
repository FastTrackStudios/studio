//! The list that brings a strip's track, or all those selected with it, to
//! a loudness by their trims or their faders. The engine measures and
//! moves them, as one step.

use gain_staging::{MatchLoudness, Target, Where};
use mixer::{LockedLevel, MixerAction, StripId};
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

/// The fader lock's row: ticked while it's locked, with the level it was
/// locked at and how far from it that came.
#[must_use]
pub fn lock(strip: StripId, locked: bool, level: Option<LockedLevel>) -> Row<Ask> {
    let kept = level.filter(|_| locked).map(|level| {
        let drift = level.drift(level.measured_lufs);
        let off = if level.holds(level.measured_lufs) {
            String::new()
        } else {
            format!(" ({drift:+.1} LU)")
        };
        format!(" · {:.1} LUFS{off}", level.target_lufs)
    });
    Row::Pick {
        label: format!("Lock volume{}", kept.unwrap_or_default()),
        checked: locked,
        edit: Ask::Edit(crate::gesture::toggle_volume_lock(strip, locked)),
    }
}

/// How a strip stands against the level it's locked at, or `asked` when it
/// isn't locked at one: the target, how far `lufs` is from it, and whether
/// that is on it.
#[must_use]
pub fn against(strip: &mixer::Strip, asked: f64, lufs: f64) -> (f64, f64, bool) {
    let level = strip.locked_level.filter(|_| strip.volume_locked).unwrap_or(LockedLevel {
        target_lufs: asked,
        measured_lufs: asked,
        tolerance_lu: mixer::LEVEL_TOLERANCE,
    });
    (level.target_lufs, level.drift(lufs), level.holds(lufs))
}

/// What `track`'s strip offers, with these tracks `picked`.
#[must_use]
pub fn menu(track: TrackId, picked: &[TrackId], locked: bool, level: Option<LockedLevel>) -> Vec<Row<Ask>> {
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
                target: level.map_or_else(Target::default, |level| Target {
                    lufs: level.target_lufs,
                    ..Target::default()
                }),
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
                        level: None,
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
        let alone = asked(menu(TrackId(1), &[TrackId(2), TrackId(3)], false, None));
        assert!(
            alone
                .iter()
                .all(|wanted| wanted.tracks.iter().eq(&[TrackId(1)]) && !wanted.together),
            "{alone:?}"
        );
        assert_eq!(alone.len(), 5);
        assert_eq!(alone[0].control, Where::LockShortTerm);
        assert_eq!(alone[0].target.lufs, -23.);
        assert!(asked(menu(TrackId(1), &[], true, None)).iter().all(|w| w.control != Where::Fader));
        let picked = asked(menu(TrackId(2), &[TrackId(2), TrackId(3)], false, None));
        assert!(picked.iter().all(|wanted| wanted.tracks.len() == 2 && wanted.check().is_ok()));
        assert_eq!(picked.iter().filter(|wanted| wanted.together).count(), 4);
    }

    #[test]
    fn a_lock_says_its_level_and_is_checked_against_it() {
        let level = LockedLevel {
            target_lufs: -20.0,
            measured_lufs: -19.5,
            tolerance_lu: 0.3,
        };
        let id = StripId::Track(TrackId(1));
        let label = |row| match row {
            Row::Pick { label, checked, .. } => (label, checked),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            label(lock(id, true, Some(level))),
            ("Lock volume · -20.0 LUFS (+0.5 LU)".to_owned(), true)
        );
        assert_eq!(label(lock(id, false, None)), ("Lock volume".to_owned(), false));
        let check = &asked(menu(TrackId(1), &[], true, Some(level)))[0];
        assert_eq!((check.control, check.target.lufs), (Where::LockShortTerm, -20.0));

        let mut strip = mixer::Strip {
            volume_locked: true,
            locked_level: Some(level),
            ..mixer::Strip::default()
        };
        assert_eq!(
            against(&strip, -23.0, -20.2),
            (-20.0, -20.2 + 20.0, true),
            "within its own tolerance"
        );
        assert!(!against(&strip, -23.0, -23.0).2, "the target asked for isn't its own");
        strip.locked_level = None;
        assert_eq!(against(&strip, -23.0, -23.0), (-23.0, 0.0, true), "locked by hand, at no level");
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
    let rows = menu(ids[0], &ids, false, None);
    assert!(rows.iter().any(|row|matches!(row,Row::Pick{edit:Ask::Stage(wanted),..} if wanted.dry_run && wanted.control==Where::Fader && wanted.tracks.len()==2)));
}

#[test]
fn the_meter_stays_on_the_clicked_strip_even_in_a_selection() {
    let ids = [TrackId(1), TrackId(2)];
    for locked in [false, true] {
        assert!(
            menu(ids[1], &ids, locked, None)
                .iter()
                .any(|row| matches!(row,Row::Pick{edit:Ask::Meter(track),..} if *track==ids[1]))
        );
    }
}
