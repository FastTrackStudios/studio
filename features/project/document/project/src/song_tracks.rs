//! Which track template the song goes by: what gives a renamed track its
//! colour, and what tracks are organised by. The song's, so everyone in it
//! gets the same colours; a template of someone's own is kept whole in the
//! song, so it's there on every computer.

use alloc::boxed::Box;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track_template::{TemplateError, TrackTemplate};

/// The template a song goes by.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "template", content = "tracks", rename_all = "snake_case")]
pub enum SongTracks {
    /// The golden template.
    #[default]
    Golden,
    /// None: a renamed track keeps its colour.
    Plain,
    /// One made from a song's tracks.
    Own(Box<TrackTemplate>),
}

/// What anyone can change about it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SongTracksAction {
    /// Go by the golden template: a renamed track takes its colours.
    UseGoldenTemplate,
    /// Go by no template: a renamed track keeps its colour.
    UseNoTemplate,
    /// Go by this template, kept whole in the song.
    UseTemplate { template: Box<TrackTemplate> },
}

/// Why it was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum SongTracksError {
    #[error("the template can't be used: {why}")]
    BadTemplate { why: TemplateError },
}

impl SongTracks {
    /// The choice after `action`; a template that can't be used is refused.
    pub fn apply(&self, action: &SongTracksAction) -> Result<SongTracks, SongTracksError> {
        Ok(match action {
            SongTracksAction::UseGoldenTemplate => SongTracks::Golden,
            SongTracksAction::UseNoTemplate => SongTracks::Plain,
            SongTracksAction::UseTemplate { template } => {
                template.check().map_err(|why| SongTracksError::BadTemplate { why })?;
                SongTracks::Own(template.clone())
            }
        })
    }

    /// The action that takes this choice to `to` (none: it's that already).
    #[must_use]
    pub fn action_to(&self, to: &SongTracks) -> Option<SongTracksAction> {
        (self != to).then(|| match to {
            SongTracks::Golden => SongTracksAction::UseGoldenTemplate,
            SongTracks::Plain => SongTracksAction::UseNoTemplate,
            SongTracks::Own(template) => SongTracksAction::UseTemplate {
                template: template.clone(),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use track_template::TemplateTrack;

    #[test]
    fn a_song_goes_by_the_golden_template_until_another_is_chosen() {
        let own = Box::new(TrackTemplate {
            name: "Live".into(),
            tracks: alloc::vec![TemplateTrack::new("Band")],
            metadata: alloc::vec![],
        });
        let start = SongTracks::default();
        assert_eq!(start, SongTracks::Golden);
        for to in [SongTracks::Plain, SongTracks::Own(own), SongTracks::Golden] {
            let action = SongTracks::Plain.action_to(&to).or_else(|| start.action_to(&to)).expect("a change");
            assert_eq!(start.apply(&action), Ok(to.clone()));
            assert_eq!(to.action_to(&to), None);
            let kept: SongTracks = serde_json::from_str(&serde_json::to_string(&to).unwrap()).unwrap();
            assert_eq!(kept, to);
        }
    }

    #[test]
    fn a_template_with_no_tracks_is_refused() {
        let action = SongTracksAction::UseTemplate { template: Box::default() };
        assert_eq!(
            SongTracks::Golden.apply(&action),
            Err(SongTracksError::BadTemplate { why: TemplateError::Empty })
        );
    }
}
