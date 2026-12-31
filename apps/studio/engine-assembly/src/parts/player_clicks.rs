//! Each player's own click (`player_click`), over the song that's open.

use player_click::{ClickAction, PlayersClick};
use project::Project as _;

use crate::Engine;

/// New ids for a click's track, its item and its sends: none in the song
/// already.
fn fresh(state: &project::ProjectState) -> impl FnMut() -> u64 {
    use std::hash::{BuildHasher as _, Hasher as _};
    let mut next = std::hash::RandomState::new().build_hasher().finish() >> 16;
    let tracks = state.tracks.all().iter().map(|track| track.id.0);
    let sends = state.routing.sends().iter().map(|send| send.id.0);
    let used: std::collections::BTreeSet<u64> = tracks.chain(sends).chain(state.items.all().iter().map(|item| item.id.0)).collect();
    move || loop {
        next = next.wrapping_add(1);
        if !used.contains(&next) {
            return next;
        }
    }
}

impl Engine {
    pub(crate) fn run_player_click(
        &self,
        action: &actions::Action,
        by: session::Author,
    ) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, read::ReadAction};
        match action {
            Action::PlayerClick(ClickAction::SetPlayersClick { outputs, every }) => {
                let state = self.project.state();
                let made = player_click_tracks::set(&state, *outputs, *every, &mut fresh(&state));
                let made = made.map_err(actions::Refusal::PlayerClick)?;
                if !made.is_empty() {
                    self.project.execute_all(made)?;
                    self.record(by, vec![action.name().to_string()], None);
                }
                Ok(None)
            }
            Action::Read(ReadAction::GetPlayersClicks) => {
                let clicks = serde_json::to_value(self.players_clicks());
                Ok(Some(clicks.expect("our own values serialize")))
            }
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// The click each player hears in the song that's open.
    pub fn players_clicks(&self) -> Vec<PlayersClick> {
        player_click_tracks::heard(&self.project.latest().project)
    }
}
