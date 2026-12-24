//! A song's tempo and meter at its start, set from its chart.
//!
//! A song's bars are laid on its tempo map, and its sections, markers and
//! the chart's own items are placed in seconds on that map. So a new tempo
//! or meter is two things done as one step: the song's own tempo actions
//! (`SetSongTempo`, `SetSongSignature`), then the chart laid over the song
//! again as every chart edit lays it, so each section's region and the
//! markers keep their bars (their ids kept).
//!
//! What it never does is move what the chart didn't make. Recorded media,
//! the guide Session built for the old tempo, markers someone added, a map
//! that changes tempo or meter later on: each is a refusal that says so,
//! because moving a bar under recorded audio, or stretching it, is not
//! something to do silently. Session's tempo actions leave each item to its
//! own timebase; here there is no choice to offer, so the edit waits for
//! Session, where there is.

use chart::{ChartAction, ChartRefusal};
use chart_apply::{COUNT_IN, END, SECTIONS_LANE, SONG_END, SONG_LANE, SONG_START};
use item::Item;
use midi_conventions::Role;
use project::{ProjectAction, ProjectState};
use tempo_map::{TempoAction, TimeSignature};

/// The song after the change, and the actions that made it (one step).
#[derive(Debug, Clone, PartialEq)]
pub struct Retimed {
    pub song: ProjectState,
    pub actions: Vec<ProjectAction>,
}

/// `song` (its chart written as `text`) playing at `tempo` and in `meter`
/// from its start, where given. `Ok(None)`: it plays so already.
///
/// # Errors
///
/// In words: a tempo or meter the map refuses, a song whose other material
/// would move against its bars (see the module), or bars that don't fit the
/// new meter as they are written. Nothing changes.
pub fn retime(song: &ProjectState, text: &str, tempo: Option<f64>, meter: Option<(u16, u16)>) -> Result<Option<Retimed>, String> {
    let tempo = tempo.map(f64::round);
    let signature = meter.map(|(numerator, denominator)| TimeSignature {
        numerator: numerator.into(),
        denominator: denominator.into(),
    });
    let new_tempo = tempo.filter(|bpm| (bpm - song.tempo.bpm).abs() > f64::EPSILON);
    let new_signature = signature.filter(|signature| *signature != song.tempo.signature);
    if new_tempo.is_none() && new_signature.is_none() {
        return Ok(None);
    }
    keeps_its_place(song)?;
    let mut actions: Vec<ProjectAction> = Vec::new();
    if let Some(bpm) = new_tempo {
        actions.push(TempoAction::SetSongTempo { bpm }.into());
    }
    if let Some(signature) = new_signature {
        actions.push(TempoAction::SetSongSignature { signature }.into());
    }
    let timed = song.apply_all(&actions).map_err(|why| why.to_string())?;
    // The chart's header says what it plays at; laid again, the sections
    // and markers follow it.
    let written = crate::chart::with_header(text, new_tempo, meter.filter(|_| new_signature.is_some()))
        .ok_or("The chart has no title line to put a tempo under")?;
    let laid = session_chart::edit(&timed, &ChartAction::SetChartText { text: written }).map_err(|why| match (new_signature, why) {
        (Some(signature), why) => format!(
            "{}/{} doesn't fit the bars as they are written: {}",
            signature.numerator,
            signature.denominator,
            // Its place is in a text no one sees: the one this would have made.
            match why {
                ChartRefusal::DoesNotRead { why, .. } => why,
                why => why.to_string(),
            }
        ),
        (None, why) => why.to_string(),
    })?;
    let song = timed.apply_all(&laid).map_err(|why| why.to_string())?;
    actions.extend(laid);
    Ok(Some(Retimed { song, actions }))
}

/// Whether the song is only what the chart lays: nothing else would move
/// against its bars, or be left behind, when they change.
fn keeps_its_place(song: &ProjectState) -> Result<(), String> {
    if let Some(point) = song.tempo.points().first() {
        return Err(format!(
            "The song's tempo or meter changes again at {:.1} s: set where it starts in Session, which moves what follows with it",
            point.at
        ));
    }
    let own = |item: &&Item| matches!(Role::of(&item.data), Some(Role::Chart | Role::ChartPart));
    let others: Vec<&Item> = song.items.all().iter().filter(|item| !own(item)).collect();
    if !others.is_empty() {
        let recorded = others.iter().filter(|item| item.kind == "audio" || item.kind == "video").count();
        let why = if recorded > 0 {
            format!(
                "it has {recorded} recorded {} that would no longer line up with its bars",
                if recorded == 1 { "clip" } else { "clips" }
            )
        } else {
            format!(
                "it has {} other {} placed against its bars",
                others.len(),
                if others.len() == 1 { "item" } else { "items" }
            )
        };
        return Err(format!(
            "The song's tempo and meter are left as they are: {why}. Change them in Session, where each can be told to follow or stay"
        ));
    }
    // What else a song places in time. Told by being anything at all: a song
    // that has it is one Session works on.
    let bare = ProjectState::default();
    let placed = [
        (
            "automation",
            song.automation != bare.automation || song.automation_items != bare.automation_items,
        ),
        ("a lighting show", song.show != bare.show),
        ("markers or regions on its tracks", song.track_marks != bare.track_marks),
        ("places to come back to", song.points_of_interest != bare.points_of_interest),
        ("comps", song.comp_holds != bare.comp_holds),
        ("edit groups", song.editing != bare.editing),
    ];
    if let Some((what, _)) = placed.iter().find(|(_, there)| *there) {
        return Err(format!(
            "The song's tempo and meter are left as they are: it has {what} that would no longer line up with its bars. Change them in Session"
        ));
    }
    let marked = |name: &str| {
        [COUNT_IN, SONG_START, SONG_END, END]
            .iter()
            .any(|m| name.trim().eq_ignore_ascii_case(m))
    };
    let own_marks = song.marks.markers().iter().all(|marker| marked(&marker.name))
        && song
            .marks
            .regions()
            .iter()
            .all(|region| matches!(region.lane, None | Some(SONG_LANE) | Some(SECTIONS_LANE)));
    if !own_marks {
        return Err("The song's tempo and meter are left as they are: it has markers or regions of its own that would no longer sit on their bars. Change them in Session".to_owned());
    }
    Ok(())
}
