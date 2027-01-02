//! An editor for tests that behaves like the engine's where the document
//! alone decides. The generated `editing::FakeEditor` answers what a test
//! tells it; this one keeps the contract's rules (`editing-conformance`):
//! it refuses what [`EditRequest::check`] refuses, answers every read the
//! document answers ([`editing::service::read_document`]), and works out
//! the edits that hear no audio: an event placed by hand without a snap,
//! ids renewed from takes. Everything that hears audio or cuts is
//! [`RequestError::NotYet`]: that's `editing-engine`'s.

use std::collections::BTreeMap;

use editing::{
    EditAnswer, EditOutcome, EditQuery, EditRequest, EditingAction, Editor, Event, EventId, Origin, RequestError, Song,
    service::read_document,
};

/// The document's half of an editor.
#[derive(Debug, Default, Clone, Copy)]
pub struct DocumentEditor;

impl DocumentEditor {
    pub fn new() -> DocumentEditor {
        DocumentEditor
    }
}

fn not_heard() -> RequestError {
    RequestError::NotYet {
        why: "the document editor hears no audio and cuts nothing: that's the editing engine's".into(),
    }
}

impl Editor for DocumentEditor {
    fn edit(&self, song: Song, request: EditRequest) -> Result<EditOutcome, RequestError> {
        request.check(&song.editing)?;
        let group = song.group(request.group())?;
        let editing = match &request {
            EditRequest::PutBack { span, by_ms, .. } => return Ok(editing::standing::put_back(&song, group, *span, *by_ms)),
            EditRequest::LockInPlace { locked, .. } => return Ok(editing::standing::lock_in_place(&song, group, *locked)),
            EditRequest::AddSnappedEvent {
                class,
                at,
                snap: false,
                now: false,
                note,
                ..
            } => {
                let mut event = Event::new(EventId(format!("{}@{:.1}", class.0, at * 1000.0)), class.clone(), *at);
                event.origin = Origin::Manual;
                event.note.clone_from(note);
                vec![EditingAction::AddEvent { id: group.id, event }]
            }
            EditRequest::RenewIds { .. } => {
                let renames: BTreeMap<EventId, EventId> = renewed(&group.events);
                if renames.is_empty() {
                    Vec::new()
                } else {
                    vec![EditingAction::RenameEvents { id: group.id, renames }]
                }
            }
            EditRequest::SetStrength {
                ids,
                place,
                classes,
                change,
                ..
            } => return editing::strength::set(&song, group, ids, place, classes, *change),
            EditRequest::MarkKinds { .. } => editing::service::kinds_marked(&song, group),
            _ => return Err(not_heard()),
        };
        Ok(EditOutcome {
            editing,
            ..EditOutcome::default()
        })
    }

    fn read(&self, song: Song, query: EditQuery) -> Result<EditAnswer, RequestError> {
        read_document(&song, &query).unwrap_or_else(|| Err(not_heard()))
    }
}

/// Each event's id as its class, its recorded millisecond and its take
/// (`class@ms~take`), where that differs from the id it has.
#[must_use]
pub fn renewed(events: &[Event]) -> BTreeMap<EventId, EventId> {
    events
        .iter()
        .map(|e| {
            let take = if e.take.0.is_empty() {
                String::new()
            } else {
                format!("~{}", e.take.0)
            };
            (e.id.clone(), EventId(format!("{}@{:.1}{take}", e.class.0, e.at * 1000.0)))
        })
        .filter(|(old, new)| old != new)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    editing_conformance::suite!(DocumentEditor::new);
}
