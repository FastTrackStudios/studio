//! The quantise bar's settings as the engine's, and what it says they'd do.

use audio_editor::{Method, Quantise};
use audio_editor_canvas::Move;
use components::MenuRow;
use editing::STRAIGHT;
use editing::{ClassLabel, EditGroup, EditQuery, EditRequest, Patch, Previewed, Target, Where};
use project::ProjectState;
use track::TrackId;

use super::Shown;
use super::hits::Picked;
use crate::Ask;

/// Either side of the picked hits, so the first and last are in, s.
const ROUND: f64 = 0.001;
/// A hit moved less than this isn't drawn moving, s.
const MOVES: f64 = 0.0005;

/// The bar's settings laid over the group's own. A grid chosen is that grid
/// and nothing else; none leaves the lines to the engine, which reads them
/// from the playing and the written part.
#[must_use]
pub fn patch(quantise: &Quantise) -> Patch {
    let reference = quantise.groove.filter(|_| quantise.follow_reference);
    Patch {
        grid: quantise.grid,
        target: reference.map(Target::Follow).or_else(|| quantise.grid.map(|_| Target::Grid)),
        // The engine counts where the second line falls between its
        // neighbours; the bar, how late it is of a whole step.
        swing: Some(STRAIGHT + if quantise.grid.is_some() { quantise.swing / 2.0 } else { 0.0 }),
        strength: Some(quantise.strength / 100.0),
        tolerance_ms: Some(quantise.leave_ms),
        groove: Some(quantise.groove.filter(|_| reference.is_none()).unwrap_or(TrackId(0))),
        method: Some(match quantise.method {
            Method::Slice => editing::Method::Slice,
            Method::Stretch => editing::Method::Stretch,
        }),
        ..Patch::default()
    }
}

/// Where it acts: from the first picked hit to the last, as recorded; none
/// picked, the whole song.
#[must_use]
pub fn place(group: &EditGroup, picked: &Picked) -> Where {
    let at = || picked.iter().filter_map(|id| group.event(id)).map(|event| event.at);
    if picked.len() < 2 || at().next().is_none() {
        return Where::everywhere();
    }
    let (from, to) = at().fold((f64::INFINITY, f64::NEG_INFINITY), |(from, to), at| (from.min(at), to.max(at)));
    Where::span((from - ROUND).max(0.0), to + ROUND)
}

/// The quantise the bar stands for.
#[must_use]
pub fn request(group: &EditGroup, picked: &Picked, quantise: &Quantise) -> EditRequest {
    EditRequest::QuantizeEvents {
        group: group.id,
        place: place(group, picked),
        settings: patch(quantise),
        lock: None,
        plan: Vec::new(),
    }
}

/// What the bar's button sends: the quantise, each mic with no lanes to be
/// cut on given them first (one just added would stay as it was while the
/// others move).
#[must_use]
pub fn asks(group: &EditGroup, picked: &Picked, quantise: &Quantise) -> Vec<Ask> {
    let bare = group.tracks.iter().any(|track| track.lanes.is_none());
    let lanes = bare.then_some(EditRequest::SetUpLanes {
        group: group.id,
        reset: false,
    });
    lanes.into_iter().chain([request(group, picked, quantise)]).map(Ask::Edit).collect()
}

/// That, tried and nothing changed; none for a group with nothing to move.
#[must_use]
pub fn preview(group: &EditGroup, picked: &Picked, quantise: &Quantise) -> Option<EditQuery> {
    (!group.events.is_empty()).then(|| EditQuery::Preview {
        request: Box::new(request(group, picked, quantise)),
        items: false,
        limit: Some(0),
        moves: Some(u32::MAX),
    })
}

/// The moves drawn over the lanes, in time order of where they go.
#[must_use]
pub fn moves(said: &Previewed, classes: &[ClassLabel]) -> Vec<Move> {
    let mut out: Vec<Move> = said
        .moves
        .iter()
        .filter_map(|moved| {
            let (from, to) = (moved.from?, moved.to?);
            let class = classes.iter().position(|class| *class == moved.class)?;
            ((to - from).abs() > MOVES).then_some(Move { from, to, class })
        })
        .collect();
    out.sort_by(|a, b| a.to.total_cmp(&b.to));
    out
}

/// The tracks it can play with: any with something on it that isn't one of
/// the mics shown.
#[must_use]
pub fn grooves(project: &ProjectState, shown: &Shown) -> Vec<(TrackId, String)> {
    let mics: Vec<TrackId> = shown.mics.iter().map(|mic| mic.track).collect();
    let filled = |track: TrackId| {
        project
            .items
            .on(track)
            .any(|item| [audio_item::KIND, MIDI].contains(&item.kind.as_str()))
    };
    project
        .tracks
        .all()
        .iter()
        .filter(|track| !mics.contains(&track.id) && filled(track.id))
        .map(|track| (track.id, track.name.clone()))
        .collect()
}

/// A MIDI item's kind: its notes say where a groove is.
const MIDI: &str = "midi";

/// Tracks with a groove, one after the other in the same folder.
struct Under {
    folder: Option<TrackId>,
    called: String,
    held: Vec<(TrackId, String)>,
}

/// The list of them: the tracks at the top by themselves, a folder's
/// inside it; and what each row, counted as the menu counts, is.
#[must_use]
pub fn groove_rows(project: &ProjectState, shown: &Shown, now: Quantise) -> (Vec<MenuRow>, Vec<(Option<TrackId>, bool)>) {
    let mut out: Vec<Under> = Vec::new();
    for (track, name) in grooves(project, shown) {
        let mut top = None;
        let mut at = project.tracks.get(track).and_then(|track| track.parent);
        while let Some(folder) = at {
            top = Some(folder);
            at = project.tracks.get(folder).and_then(|track| track.parent);
        }
        match (top, out.last_mut()) {
            (Some(folder), Some(last)) if last.folder == Some(folder) => last.held.push((track, name)),
            (Some(folder), _) => {
                let called = project.tracks.get(folder).map_or_else(String::new, |track| track.name.clone());
                out.push(Under {
                    folder: Some(folder),
                    called,
                    held: vec![(track, name)],
                });
            }
            (None, _) => out.push(Under {
                folder: None,
                called: String::new(),
                held: vec![(track, name)],
            }),
        }
    }
    let row = |(track, name): &(TrackId, String)| MenuRow::item(name.clone(), !now.follow_reference && now.groove == Some(*track));
    let (mut rows, mut picks) = (vec![MenuRow::item("The grid", now.groove.is_none())], vec![(None, false)]);
    let mut references = Vec::new();
    for (id, name) in grooves(project, shown) {
        references.push(MenuRow::item(name, now.follow_reference && now.groove == Some(id)));
        picks.push((Some(id), true));
    }
    if !references.is_empty() {
        rows.push(MenuRow::submenu("Follow a reference track", references));
        picks.insert(1, (None, false));
    }
    for Under { folder, called, held } in out {
        if folder.is_some() {
            picks.push((None, false));
            rows.push(MenuRow::submenu(called, held.iter().map(row).collect()));
        } else {
            rows.extend(held.iter().map(row));
        }
        picks.extend(held.iter().map(|(track, _)| (Some(*track), false)));
    }
    (rows, picks)
}

/// The grid as the bar's buttons have it: the straight part, and whether
/// it's in triplets.
#[must_use]
pub fn split(grid: u32) -> (u32, bool) {
    if grid.is_multiple_of(3) {
        (grid / 3 * 2, true)
    } else {
        (grid, false)
    }
}

/// The two put together again.
#[must_use]
pub const fn joined(straight: u32, triplet: bool) -> u32 {
    if triplet { straight / 2 * 3 } else { straight }
}

#[cfg(test)]
mod tests {
    use super::*;
    use editing::{EditGroupId, Event, EventId, Preset, Timing};

    fn group() -> EditGroup {
        let mut group = EditGroup::new(EditGroupId(1), "Kit", Preset::plain());
        for (id, at) in [("a", 1.0), ("b", 1.5), ("c", 2.25)] {
            group.events.push(Event::new(EventId(id.into()), ClassLabel::new("Kick"), at));
        }
        group
    }

    #[test]
    fn a_grid_chosen_is_that_grid_and_none_leaves_the_lines_to_the_engine() {
        let chosen = patch(&Quantise {
            grid: Some(12),
            swing: 33.4,
            strength: 50.0,
            leave_ms: 8.0,
            groove: Some(TrackId(4)),
            follow_reference: false,
            method: Method::Stretch,
        });
        assert_eq!((chosen.grid, chosen.target), (Some(12), Some(Target::Grid)));
        assert_eq!(
            (chosen.swing, chosen.strength, chosen.tolerance_ms),
            (Some(66.7), Some(0.5), Some(8.0))
        );
        assert_eq!((chosen.groove, chosen.method), (Some(TrackId(4)), Some(editing::Method::Stretch)));
        let open = patch(&Quantise {
            swing: 20.0,
            ..Quantise::default()
        });
        assert_eq!(
            (open.grid, open.target, open.swing, open.groove),
            (None, None, Some(STRAIGHT), Some(TrackId(0))),
            "no grid: nothing to swing"
        );
    }

    #[test]
    fn a_mic_with_no_lanes_is_given_them_before_the_cut() {
        let mut group = group();
        let sent = |group: &EditGroup| -> Vec<&'static str> {
            asks(group, &Picked::default(), &Quantise::default())
                .iter()
                .map(|ask| match ask {
                    Ask::Edit(EditRequest::SetUpLanes { reset: false, .. }) => "lanes",
                    Ask::Edit(EditRequest::QuantizeEvents { .. }) => "quantize",
                    _ => "else",
                })
                .collect()
        };
        let mut mic = editing::GroupTrack::new(TrackId(1), []);
        mic.lanes = Some(editing::EditLanes {
            source: comping::LaneId(1),
            edit: comping::LaneId(2),
        });
        group.tracks = vec![mic];
        assert_eq!(sent(&group), ["quantize"]);
        group.tracks.push(editing::GroupTrack::new(TrackId(2), []));
        assert_eq!(sent(&group), ["lanes", "quantize"]);
    }

    #[test]
    fn it_acts_from_the_first_picked_hit_to_the_last_else_everywhere() {
        let picked = |ids: &[&str]| ids.iter().map(|id| EventId((*id).into())).collect::<Picked>();
        assert!(place(&group(), &picked(&[])).is_everywhere());
        assert!(
            place(&group(), &picked(&["b"])).is_everywhere(),
            "one hit picked is where you are, not a stretch"
        );
        let spans = place(&group(), &picked(&["c", "a"])).spans;
        assert!((spans[0].from - 0.999).abs() < 1e-9 && (spans[0].to - 2.251).abs() < 1e-9);
        assert!(
            preview(&group(), &picked(&[]), &Quantise::default()).is_some(),
            "drawn before the mics have their lanes"
        );
        let empty = EditGroup::new(EditGroupId(1), "Kit", Preset::plain());
        assert_eq!(preview(&empty, &picked(&[]), &Quantise::default()), None, "nothing to move");
    }

    #[test]
    fn a_move_is_drawn_when_it_goes_somewhere_and_its_drum_is_shown() {
        let moved = |id: &str, class: &str, from, to| editing::Moved {
            id: EventId(id.into()),
            class: ClassLabel::new(class),
            from,
            to,
        };
        let said = Previewed {
            report: editing::Report::default(),
            before: Timing::default(),
            after: Timing::default(),
            moves: vec![
                moved("a", "Kick", Some(2.01), Some(2.0)),
                moved("b", "Snare", Some(1.02), Some(1.0)),
                moved("c", "Kick", Some(3.0), Some(3.0002)),
                moved("d", "Kick", Some(4.0), None),
                moved("e", "Ride", Some(5.1), Some(5.0)),
            ],
            spots: Vec::new(),
            counts: Default::default(),
            items: Vec::new(),
        };
        let drawn = moves(&said, &[ClassLabel::new("Kick"), ClassLabel::new("Snare")]);
        assert_eq!(
            drawn,
            [
                Move {
                    from: 1.02,
                    to: 1.0,
                    class: 1
                },
                Move {
                    from: 2.01,
                    to: 2.0,
                    class: 0
                }
            ]
        );
    }

    #[test]
    fn a_grid_is_a_straight_one_and_whether_its_in_triplets() {
        for (grid, _) in audio_editor::GRIDS {
            let (straight, triplet) = split(grid);
            assert!([4, 8, 16, 32].contains(&straight), "{grid}: {straight}");
            assert_eq!(joined(straight, triplet), grid);
        }
    }
}

#[test]
fn follow_reference_is_distinct_from_copying_a_groove() {
    let q = Quantise {
        groove: Some(TrackId(7)),
        follow_reference: true,
        ..Quantise::default()
    };
    assert_eq!(patch(&q).target, Some(Target::Follow(TrackId(7))));
    assert_eq!(patch(&q).groove, Some(TrackId(0)));
    assert_eq!(patch(&Quantise { groove: None, ..q }).target, None);
}
