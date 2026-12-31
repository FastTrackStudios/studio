//! The set's own moves on the cue line: what's queued is called without
//! anybody saying it.

use call::{Call, CallKind, MOST_LETTERS};
use setlist::{MoveTo, Performance};

/// What the move `performance` has queued is called, from entry `entry` on
/// computer `at`; `section`: the region the song is in.
pub fn of_the_set(performance: &Performance, section: Option<u64>, at: u64) -> Option<Call> {
    let (kind, text, lands_at) = match performance.queued.as_ref().map(|queued| (&queued.to, queued.lands_at)) {
        Some((MoveTo::Section { section: to, name, .. }, lands)) if section == Some(*to) => {
            (CallKind::Again, format!("{name} again"), Some(lands))
        }
        Some((MoveTo::Section { name, .. }, lands)) => (CallKind::Custom, name.clone(), Some(lands)),
        Some((MoveTo::End { .. }, lands)) => (CallKind::End, CallKind::End.words().to_string(), Some(lands)),
        Some((MoveTo::Stop { .. }, lands)) => (CallKind::End, "Stop".to_string(), Some(lands)),
        None if performance.vamping.is_some() => (CallKind::Vamp, CallKind::Vamp.words().to_string(), None),
        None => return None,
    };
    Some(Call {
        text: text.chars().take(MOST_LETTERS).collect(),
        kind,
        lands_at,
        over_at: lands_at,
        entry: Some(performance.current.0),
        by: String::new(),
        at,
        queued: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use setlist::{EntryId, QueuedMove};

    #[test]
    fn a_queued_move_is_called_by_what_it_does_and_where_it_lands() {
        let mut performance = Performance {
            setlist: setlist::SetlistId("gig".into()),
            current: EntryId(3),
            live: true,
            hearing: setlist::Hearing::default(),
            playable: vec![EntryId(3)],
            vamping: None,
            queued: None,
            stems: vec![],
            pad: setlist::Pad::default(),
            nudge_percent: 0.0,
        };
        assert_eq!(of_the_set(&performance, Some(2), 7), None);
        performance.vamping = Some(2);
        let vamp = of_the_set(&performance, Some(2), 7).unwrap();
        assert_eq!(
            (vamp.text.as_str(), vamp.lands_at, vamp.over_at, vamp.entry, vamp.at),
            ("Vamp", None, None, Some(3), 7)
        );
        assert!(vamp.queued);
        let chorus = |section| MoveTo::Section {
            section,
            name: "Chorus".into(),
            start: 4.0,
        };
        let stop = MoveTo::Stop { fade_ms: 0 };
        for (to, kind, text) in [
            (chorus(2), CallKind::Again, "Chorus again"),
            (chorus(5), CallKind::Custom, "Chorus"),
            (MoveTo::End { start: 9.0 }, CallKind::End, "End"),
            (stop, CallKind::End, "Stop"),
        ] {
            performance.queued = Some(QueuedMove {
                to,
                lands_at: 6.0,
                late: false,
                count_in: 0,
            });
            let call = of_the_set(&performance, Some(2), 7).unwrap();
            assert_eq!(
                (call.kind, call.text.as_str(), call.lands_at, call.over_at),
                (kind, text, Some(6.0), Some(6.0))
            );
        }
    }
}
