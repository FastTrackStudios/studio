//! The cue list by hand: GO takes the next cue, back the one before, go to
//! a named one, release lets go so the timeline shows again. The hand take
//! plays over the timeline's lights (the contract's "hand and timeline":
//! it takes over what it sets, a dimmer is the higher of the two), on wall
//! time. Here is only which cue each takes; the engine plays it.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{CueId, CueListId, ShowDocument};

/// Everything a person does to the cue list by hand. As JSON
/// `{"action": "go"}`, `{"action": "go_to", "list": 1, "cue": 3}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum HandAction {
    /// The next cue (the first, with none taken), in its list's order; at
    /// the end, the first again when the list wraps. Refused when the one
    /// taken is gone from its list: what's next to it nobody knows.
    Go,
    /// The cue before the one taken.
    Back,
    /// This cue now.
    GoTo { list: CueListId, cue: CueId },
    /// Let go: the timeline's lights show again.
    Release,
}

/// Why a hand action was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum HandError {
    #[error("the show has no cues to take")]
    NoCues,
    #[error("the last cue is taken and the list doesn't wrap")]
    AtTheEnd,
    #[error("no cue is before the one taken")]
    AtTheStart,
    #[error("there's no cue {cue} in list {list}", cue = cue.0, list = list.0)]
    NoSuchCue { list: CueListId, cue: CueId },
    /// The song open isn't the one playing yet: its cues aren't those lit.
    #[error("the next song is coming in: its cues can be taken once it plays")]
    SongComing,
}

impl ShowDocument {
    /// The cue taken by hand after `action`, from `now` (none: let go), or
    /// why it's refused.
    ///
    /// # Errors
    /// [`HandError`]: no cue to take there.
    pub fn hand(&self, now: Option<(CueListId, CueId)>, action: HandAction) -> Result<Option<(CueListId, CueId)>, HandError> {
        let place = |list: CueListId, cue: CueId| {
            self.list(list)
                .and_then(|l| l.cues.iter().position(|c| c.id == cue).map(|at| (l, at)))
        };
        match action {
            HandAction::Release => Ok(None),
            HandAction::GoTo { list, cue } => place(list, cue)
                .map(|_| Some((list, cue)))
                .ok_or(HandError::NoSuchCue { list, cue }),
            HandAction::Go => match now
                .map(|(list, cue)| place(list, cue).ok_or(HandError::NoSuchCue { list, cue }))
                .transpose()?
            {
                None => {
                    let first = self.lists.iter().find_map(|l| l.cues.first().map(|c| (l.id, c.id)));
                    first.map(Some).ok_or(HandError::NoCues)
                }
                Some((list, at)) => match list.cues.get(at + 1) {
                    Some(next) => Ok(Some((list.id, next.id))),
                    None if list.wrap => Ok(list.cues.first().map(|c| (list.id, c.id))),
                    None => Err(HandError::AtTheEnd),
                },
            },
            HandAction::Back => match now.and_then(|(list, cue)| place(list, cue)) {
                Some((list, at)) if at > 0 => Ok(Some((list.id, list.cues[at - 1].id))),
                _ => Err(HandError::AtTheStart),
            },
        }
    }
}

/// The JSON Schema of [`HandAction`].
pub fn hand_schema() -> schemars::Schema {
    schemars::schema_for!(HandAction)
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;
    use crate::{Cue, CueList};

    fn show(wrap: bool) -> ShowDocument {
        let list = CueList {
            id: CueListId(1),
            name: "Song".into(),
            cues: vec![Cue::new(CueId(1), "A"), Cue::new(CueId(2), "B")],
            triggers: vec![],
            wrap,
            restart: crate::ListRestart::First,
        };
        ShowDocument {
            lists: vec![list],
            ..ShowDocument::default()
        }
    }

    #[test]
    fn go_takes_the_next_cue_and_back_the_one_before() {
        let show = show(false);
        let a = Some((CueListId(1), CueId(1)));
        let b = Some((CueListId(1), CueId(2)));
        assert_eq!(show.hand(None, HandAction::Go), Ok(a), "the first, with none taken");
        assert_eq!(show.hand(a, HandAction::Go), Ok(b));
        assert_eq!(show.hand(b, HandAction::Go), Err(HandError::AtTheEnd));
        assert_eq!(self::show(true).hand(b, HandAction::Go), Ok(a), "a list that wraps");
        assert_eq!(show.hand(b, HandAction::Back), Ok(a));
        assert_eq!(show.hand(a, HandAction::Back), Err(HandError::AtTheStart));
        assert_eq!(show.hand(None, HandAction::Back), Err(HandError::AtTheStart));
        // The cue taken deleted: not the show's first cue in the middle of it.
        let (list, cue) = (CueListId(1), CueId(9));
        assert_eq!(
            show.hand(Some((list, cue)), HandAction::Go),
            Err(HandError::NoSuchCue { list, cue })
        );
    }

    #[test]
    fn go_to_takes_a_cue_that_is_there_and_release_lets_go() {
        let show = show(false);
        assert_eq!(
            show.hand(
                None,
                HandAction::GoTo {
                    list: CueListId(1),
                    cue: CueId(2)
                }
            ),
            Ok(Some((CueListId(1), CueId(2))))
        );
        assert_eq!(
            show.hand(
                None,
                HandAction::GoTo {
                    list: CueListId(1),
                    cue: CueId(9)
                }
            ),
            Err(HandError::NoSuchCue {
                list: CueListId(1),
                cue: CueId(9)
            })
        );
        assert_eq!(show.hand(Some((CueListId(1), CueId(1))), HandAction::Release), Ok(None));
        assert_eq!(ShowDocument::default().hand(None, HandAction::Go), Err(HandError::NoCues));
    }

    #[test]
    fn hand_actions_read_as_json() {
        let go_to: HandAction = serde_json::from_str(r#"{"action": "go_to", "list": 1, "cue": 3}"#).unwrap();
        assert_eq!(
            go_to,
            HandAction::GoTo {
                list: CueListId(1),
                cue: CueId(3)
            }
        );
        assert!(hand_schema().as_object().is_some());
    }
}
