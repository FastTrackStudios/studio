use super::*;
use alloc::vec;

const ITEM: ItemId = ItemId(1);

fn hear(notes: Vec<HeardNote>, ms: Option<u32>) -> Result<(), MidiAuditionError> {
    MidiAuditionAction::HearNotes { item: ITEM, notes, ms }.check()
}

const fn note(pitch: u8, velocity: u8, channel: u8) -> HeardNote {
    HeardNote { pitch, velocity, channel }
}

#[test]
fn a_chord_silence_and_a_solo_can_be_heard() {
    assert_eq!(hear(vec![note(60, 100, 0), note(127, 1, 15)], Some(LONGEST_MS)), Ok(()));
    assert_eq!(hear(vec![], None), Ok(()));
    assert_eq!(MidiAuditionAction::SoloItems { items: vec![ITEM] }.check(), Ok(()));
}

#[test]
fn what_no_instrument_can_be_sent_is_refused() {
    for bad in [note(128, 100, 0), note(60, 0, 0), note(60, 128, 0), note(60, 100, 16)] {
        let HeardNote { pitch, velocity, channel } = bad;
        assert_eq!(
            hear(vec![note(60, 100, 0), bad], None),
            Err(MidiAuditionError::BadNote { pitch, velocity, channel })
        );
    }
    let (count, most) = (MOST_NOTES + 1, MOST_NOTES);
    assert_eq!(
        hear(vec![note(60, 100, 0); count], None),
        Err(MidiAuditionError::TooMany { count, most })
    );
    for ms in [0, LONGEST_MS + 1] {
        assert_eq!(hear(vec![], Some(ms)), Err(MidiAuditionError::TooLong { ms, most: LONGEST_MS }));
    }
}

#[test]
fn it_reads_as_json_with_a_channel_and_a_time_left_out() {
    let said = serde_json::json!({"action": "hear_notes", "item": 1, "notes": [{"pitch": 60, "velocity": 90}]});
    let read: MidiAuditionAction = serde_json::from_value(said).unwrap();
    let notes = vec![note(60, 90, 0)];
    assert_eq!(
        read,
        MidiAuditionAction::HearNotes {
            item: ITEM,
            notes,
            ms: None
        }
    );
}
