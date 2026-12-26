//! The host's live mark (`CLAP_EVENT_IS_LIVE`) read off each event: every
//! event is played, and the marked ones are also the ones played live while
//! the document plays (a host that marks but never handed over playback).
//! And a timeline offered but not handed over (REAPER) is checked from the
//! main thread every quarter second.

use std::collections::VecDeque;

use nice_plug::context::process::SendEventError;
use nice_plug::midi::{Channel, Key, VoiceID};
use nice_plug::prelude::*;
use sampler_bank::LiveEvent;

use crate::plugin::{SignalClap, collect_events};

/// A block's events as nice-plug's CLAP wrapper hands them over, each with
/// the host's mark. Only the events are asked for.
struct Host {
    events: VecDeque<(NoteEvent<()>, bool)>,
    /// What the plug-in asked the main thread for.
    asked: std::cell::RefCell<Vec<crate::plugin::Task>>,
}

impl ProcessContext<SignalClap> for Host {
    fn plugin_api(&self) -> PluginApi {
        PluginApi::Clap
    }
    fn execute_background(&self, _: crate::plugin::Task) {
        unreachable!("not asked")
    }
    fn execute_gui(&self, task: crate::plugin::Task) {
        self.asked.borrow_mut().push(task);
    }
    fn transport(&self) -> &Transport {
        unreachable!("not asked")
    }
    fn next_event(&mut self) -> Option<NoteEvent<()>> {
        self.events.pop_front().map(|(event, _)| event)
    }
    fn next_event_with_live(&mut self) -> Option<(NoteEvent<()>, bool)> {
        self.events.pop_front()
    }
    fn try_send_event(&mut self, event: NoteEvent<()>) -> Result<(), (NoteEvent<()>, SendEventError)> {
        Err((event, SendEventError::NoOutputBuffer))
    }
    fn set_latency_samples(&self, _: u32) {}
    fn request_restart(&self) {}
    fn set_current_voice_capacity(&self, _: u32) {}
}

fn on(timing: u32, note: u8) -> NoteEvent<()> {
    NoteEvent::NoteOn {
        timing,
        voice_id: VoiceID::Wildcard,
        channel: Channel::Number(0),
        key: Key::Number(note),
        velocity: 100.0 / 127.0,
    }
}

#[test]
fn the_events_the_host_marks_live_are_kept_apart_and_every_event_is_played() {
    let mut host = Host {
        asked: std::cell::RefCell::default(),
        events: VecDeque::from([(on(0, 60), false), (on(10, 72), true), (on(20, 62), false), (on(30, 74), true)]),
    };
    let (mut all, mut marked) = (Vec::with_capacity(8), Vec::with_capacity(8));
    collect_events(&mut host, &mut all, &mut marked, 64);
    let note = |at: u32, note: u8| (at, LiveEvent::NoteOn { note, velocity: 100 });
    assert_eq!(all, vec![note(0, 60), note(10, 72), note(20, 62), note(30, 74)]);
    assert_eq!(marked, vec![note(10, 72), note(30, 74)]);
}

/// Blocks of 480 (a hundred a second at 48 kHz) for `seconds` of audio
/// through the check.
fn check_for(plugin: &mut SignalClap, host: &mut Host, seconds: f64) {
    for _ in 0..(seconds * 100.0) as usize {
        plugin.check_timeline(host, 480);
    }
}

#[test]
fn a_timeline_offered_but_not_handed_over_is_checked_every_quarter_second() {
    let mut plugin = SignalClap::default();
    let mut host = Host {
        asked: std::cell::RefCell::default(),
        events: VecDeque::new(),
    };
    check_for(&mut plugin, &mut host, 1.0);
    assert!(host.asked.borrow().is_empty(), "no timeline offered: nothing to check");
    plugin.shared().status.version.store(2, std::sync::atomic::Ordering::Relaxed);
    check_for(&mut plugin, &mut host, 1.0);
    assert_eq!(*host.asked.borrow(), vec![crate::plugin::Task::CheckTimeline; 4], "four a second");
    host.asked.borrow_mut().clear();
    plugin.shared().set_claimed(true);
    check_for(&mut plugin, &mut host, 1.0);
    assert!(host.asked.borrow().is_empty(), "handed over: the host says what changed");
}

/// A state loaded while it plays (the host's undo) brings its live setting,
/// and a change made here is told to the host once.
#[test]
fn a_state_loaded_while_it_plays_brings_its_live_setting() {
    use std::sync::atomic::Ordering;
    let mut plugin = SignalClap::default();
    let mut host = Host {
        asked: std::cell::RefCell::default(),
        events: VecDeque::new(),
    };
    *plugin.saved().live_version.write().unwrap() = "off".into();
    plugin.shared().status.dirty.store(true, Ordering::Relaxed);
    for _ in 0..100 {
        plugin.check_patch(&mut host, 480);
    }
    assert!(!crate::live::LiveSetting::unpack(plugin.shared().status.live.load(Ordering::Relaxed)).on);
    assert_eq!(*host.asked.borrow(), vec![crate::plugin::Task::Changed]);
}
