use chart::{ChartAction, ChartRefusal};
use item::ItemAction;
use project::{ProjectAction, ProjectError, ProjectRefusal, ProjectState};
use song_key::SongKeyAction;

/// Apply a whole-song key change at its place in the batch. A set entry
/// can supply the starting key immediately before the change.
pub(super) fn apply(song: &ProjectState, actions: &[ProjectAction]) -> Result<ProjectState, ProjectError> {
    let changes_key = |action: &ProjectAction| matches!(action, ProjectAction::SongKey(SongKeyAction::ChangeSongKey { .. }));
    let Some(at) = actions.iter().position(changes_key) else {
        return song.apply_all(actions);
    };
    let mut next = song.apply_all(&actions[..at])?;
    for run in actions[at..].chunk_by(|_, action| !changes_key(action)) {
        let [ProjectAction::SongKey(SongKeyAction::ChangeSongKey { root, .. }), rest @ ..] = run else {
            unreachable!("each run starts with a change of key")
        };
        let from = next.key.key();
        next = next.apply(&run[0])?;
        if let Some(from) = from.filter(|from| from.root != *root) {
            transpose(&mut next, song_key::interval(from.root, *root) as i8)?;
        }
        if !rest.is_empty() {
            next = next.apply_all(rest)?;
        }
    }
    Ok(next)
}

/// The project's rule pitches the audio. Here the chart reader can also
/// move the written notes, before anything is committed to the document.
fn transpose(song: &mut ProjectState, semitones: i8) -> Result<(), ProjectError> {
    let refused = |why: ChartRefusal| ProjectRefusal::Unreadable { why: why.to_string() };
    if let Some(text) = &mut song.chart.text {
        *text = chart_editing::transpose(text, semitones).map_err(refused)?;
    }
    if song.chart.document.is_none() && chart_editing::chart_item(song).is_none() {
        return Ok(());
    }
    // A chart edit normally lays out the song again. Only the notation
    // changes here. Preserve the key map, regions, timing and item spans.
    let action = ChartAction::TransposeChart { semitones, bars: None };
    for edit in session_chart::edit(song, &action).map_err(refused)? {
        let notation = match &edit {
            ProjectAction::SongChart(song_chart::SongChartAction::SetDocument { .. }) => true,
            ProjectAction::Item(ItemAction::SetItemData { id, .. }) => song.items.get(*id).is_some_and(|item| {
                matches!(
                    midi_conventions::Role::of(&item.data),
                    Some(midi_conventions::Role::Chart | midi_conventions::Role::ChartPart)
                )
            }),
            _ => false,
        };
        if notation {
            *song = song.apply(&edit)?;
        }
    }
    Ok(())
}
