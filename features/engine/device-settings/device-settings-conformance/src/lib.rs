//! The device-settings contract's promises, as tests any
//! [`DeviceSettingsStore`] can run. Every implementation, fakes included,
//! runs them with one line in a test file:
//!
//! ```ignore
//! device_settings_conformance::suite!(Store::new); // Store::new(IS_ACTION) -> impl DeviceSettingsStore
//! ```
//!
//! The way to make one takes `is_action`: which names are actions, here
//! only `transport.play`.

use audio_device::OutputAction;
use device_settings::{DeviceAction, DeviceSettings, DeviceSettingsStore};
use key_bindings::{Binding, Context, KeyAction, KeyError, Keys};
use render_ahead::RenderAheadAction;
use transport::{StopBehaviour, TransportPreferenceAction};

/// The one action these tests' stores know.
pub const IS_ACTION: fn(&str) -> bool = |name| name == "transport.play";

fn bind(run: &str) -> DeviceAction {
    DeviceAction::KeyBindings(KeyAction::BindKeys {
        profile: "Mine".into(),
        binding: Binding {
            keys: Keys::parse("<C-s>").expect("keys"),
            context: Context::Global,
            run: action_call::Call::new(run),
            description: None,
            release: None,
        },
    })
}

/// Nothing kept yet: every group is its default.
pub fn a_new_store_holds_the_defaults<S: DeviceSettingsStore>(new: impl Fn(fn(&str) -> bool) -> S) {
    let store = new(IS_ACTION);
    assert_eq!(store.settings(), DeviceSettings::default());
    assert_eq!(store.trouble(), None);
}

/// Each group's change is answered, held, and touches no other group.
pub fn each_change_is_answered_and_held<S: DeviceSettingsStore>(new: impl Fn(fn(&str) -> bool) -> S) {
    let store = new(IS_ACTION);
    let changes = [
        DeviceAction::Transport(TransportPreferenceAction::SetStopBehaviour {
            behaviour: StopBehaviour::Stay,
        }),
        DeviceAction::RenderAhead(RenderAheadAction::SetRenderAhead {
            on: Some(false),
            depth_ms: Some(400),
            block_frames: None,
        }),
        DeviceAction::Output(OutputAction::ChooseOutput {
            output_device: Some("Scarlett".into()),
            sample_rate: Some(48_000),
            buffer_size: None,
        }),
        DeviceAction::KeyBindings(KeyAction::AddProfile { name: "Mine".into() }),
        bind("transport.play"),
        DeviceAction::KeyBindings(KeyAction::UseProfile { name: Some("Mine".into()) }),
    ];
    let mut expected = DeviceSettings::default();
    for change in changes {
        expected = expected.apply(&change, &IS_ACTION).expect("the rule takes it");
        let answered = store.change(change.clone()).unwrap_or_else(|why| panic!("{change:?}: {why}"));
        assert_eq!(answered, expected, "{change:?} answers the settings after it");
        assert_eq!(store.settings(), expected, "{change:?} is held");
    }
    assert_eq!(store.settings().output.buffer_size, 0, "what a change leaves out stays");
}

/// A change the group's rule refuses is refused, and changes nothing.
pub fn a_refused_change_changes_nothing<S: DeviceSettingsStore>(new: impl Fn(fn(&str) -> bool) -> S) {
    let store = new(IS_ACTION);
    store
        .change(DeviceAction::KeyBindings(KeyAction::AddProfile { name: "Mine".into() }))
        .expect("a profile");
    let before = store.settings();
    assert_eq!(
        store.change(bind("no.such")),
        Err(KeyError::UnknownAction { name: "no.such".into() })
    );
    assert_eq!(
        store.change(DeviceAction::KeyBindings(KeyAction::RemoveProfile { name: "Theirs".into() })),
        Err(KeyError::NoSuchProfile { name: "Theirs".into() })
    );
    assert_eq!(store.settings(), before);
}

/// Each promise is a test in the crate that calls this.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        #[test]
        fn a_new_store_holds_the_defaults() {
            $crate::a_new_store_holds_the_defaults($new);
        }
        #[test]
        fn each_change_is_answered_and_held() {
            $crate::each_change_is_answered_and_held($new);
        }
        #[test]
        fn a_refused_change_changes_nothing() {
            $crate::a_refused_change_changes_nothing($new);
        }
    };
}
