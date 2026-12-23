//! What a panel's changes are sent as: one gesture, one edit.

use effect_chains::{EffectsAction, Owner};
use effect_panel::Change;
use signal::ChainAction;
use signal_view_model::SignalEdit;

use crate::panel_edit;

fn sent(changes: Vec<Change>) -> Option<SignalEdit> {
    panel_edit(Owner::Master, "Main", "7", changes)
}

fn model(value: f64) -> Change {
    Change::Parameter { id: "model".into(), value }
}

/// A face shows one algorithm, so choosing it writes both: an undo that took
/// back only one would leave the face over another algorithm.
#[test]
fn a_view_and_the_algorithm_it_shows_are_undone_together() {
    let Some(SignalEdit::Together(both)) = sent(vec![Change::Face(Some("fts.eq.pultec".into())), model(1.0)]) else {
        panic!("one edit")
    };
    let [
        EffectsAction {
            action: ChainAction::SetBlockFace { face, .. },
            ..
        },
        EffectsAction {
            action: ChainAction::EditBlock { changes, .. },
            ..
        },
    ] = &both[..]
    else {
        panic!("{both:?}")
    };
    assert_eq!(face.as_deref(), Some("fts.eq.pultec"));
    assert_eq!(changes[..], [("model".to_owned(), 1.0)]);
}

#[test]
fn a_change_alone_is_the_edit_it_is_and_none_is_none() {
    assert!(matches!(sent(vec![Change::Face(None)]), Some(SignalEdit::Effects(_))));
    assert!(matches!(
        sent(vec![model(1.0), model(2.0)]),
        Some(SignalEdit::Effects(EffectsAction {
            action: ChainAction::EditBlock { .. },
            ..
        }))
    ));
    assert_eq!(sent(vec![Change::Pick("ir".into())]), None);
    assert_eq!(sent(Vec::new()), None);
}
