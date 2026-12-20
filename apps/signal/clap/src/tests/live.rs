//! An instance's live setting: its saved word read and written back, packed
//! for the audio thread and unpacked the same, and each of the editor's
//! gestures as a value.

use sampler_dsp::LiveOverride;

use crate::live::{INTERVAL_MAX, LiveSetting, TRANSITION_MS, pack_patch, unpack_patch};

fn setting(on: bool, transition_ms: Option<u32>, legato_interval_max: Option<u8>) -> LiveSetting {
    LiveSetting {
        on,
        over: LiveOverride {
            transition_ms,
            legato_interval_max,
        },
    }
}

#[test]
fn the_saved_word_reads_and_writes_back() {
    assert_eq!(
        LiveSetting::parse(""),
        Some(LiveSetting::default()),
        "nothing saved: on, the patch's"
    );
    assert_eq!(LiveSetting::default(), setting(true, None, None));
    assert_eq!(LiveSetting::parse("off"), Some(setting(false, None, None)));
    assert_eq!(
        LiveSetting::parse("on transition 60 interval 3"),
        Some(setting(true, Some(60), Some(3)))
    );
    assert_eq!(LiveSetting::parse("interval 4"), Some(setting(true, None, Some(4))));
    for one in [
        setting(false, Some(90), None),
        setting(true, None, Some(5)),
        setting(true, Some(10), Some(0)),
        LiveSetting::default(),
    ] {
        assert_eq!(LiveSetting::parse(&one.word()), Some(one), "{}", one.word());
    }
    // Out of range is brought in; a word it can't read is refused.
    assert_eq!(
        LiveSetting::parse("transition 5000"),
        Some(setting(true, Some(*TRANSITION_MS.end()), None))
    );
    assert_eq!(LiveSetting::parse("interval 40"), Some(setting(true, None, Some(INTERVAL_MAX))));
    assert_eq!(LiveSetting::parse("loud"), None);
    assert_eq!(LiveSetting::parse("transition"), None);
}

#[test]
fn packed_for_the_audio_thread_it_unpacks_the_same() {
    for one in [
        setting(false, None, None),
        setting(true, Some(300), Some(12)),
        setting(true, Some(10), Some(0)),
        LiveSetting::default(),
    ] {
        assert_eq!(LiveSetting::unpack(one.pack()), one);
    }
    assert_ne!(setting(true, None, None).pack(), setting(false, None, None).pack());
    assert_eq!(unpack_patch(pack_patch(40, 2)), (40, 2));
}

#[test]
fn each_gesture_is_a_value() {
    let patch_ms = 40;
    let now = LiveSetting::default();
    assert!(!now.toggled().on && now.toggled().toggled().on);
    // A step starts from the patch's when the instance has set none.
    assert_eq!(now.stepped_transition(true, patch_ms).over.transition_ms, Some(50));
    assert_eq!(now.stepped_transition(false, patch_ms).over.transition_ms, Some(30));
    assert_eq!(
        setting(true, Some(10), None).stepped_transition(false, patch_ms).over.transition_ms,
        Some(10),
        "no shorter than 10 ms"
    );
    assert_eq!(
        setting(true, Some(300), None).stepped_transition(true, patch_ms).over.transition_ms,
        Some(300),
        "no longer than 300 ms"
    );
    assert_eq!(now.stepped_interval(true, 2).over.legato_interval_max, Some(3));
    assert_eq!(
        setting(true, None, Some(0)).stepped_interval(false, 2).over.legato_interval_max,
        Some(0)
    );
    assert_eq!(
        setting(true, None, Some(INTERVAL_MAX))
            .stepped_interval(true, 2)
            .over
            .legato_interval_max,
        Some(INTERVAL_MAX)
    );
    // A double click puts the patch's back, leaving the rest.
    let set = setting(false, Some(70), Some(4));
    assert_eq!(set.patch_transition(), setting(false, None, Some(4)));
    assert_eq!(set.patch_interval(), setting(false, Some(70), None));
}
