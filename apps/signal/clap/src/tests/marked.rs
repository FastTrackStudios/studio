//! The host's live mark (`CLAP_EVENT_IS_LIVE`) read off each event: every
//! event is played, and the marked ones are also the ones played live while
//! the document plays (a host that marks but never handed over playback).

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
}

impl ProcessContext<SignalClap> for Host {
    fn plugin_api(&self) -> PluginApi {
        PluginApi::Clap
    }
    fn execute_background(&self, _: ()) {
        unreachable!("not asked")
    }
    fn execute_gui(&self, _: ()) {
        unreachable!("not asked")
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
        events: VecDeque::from([(on(0, 60), false), (on(10, 72), true), (on(20, 62), false), (on(30, 74), true)]),
    };
    let (mut all, mut marked) = (Vec::with_capacity(8), Vec::with_capacity(8));
    collect_events(&mut host, &mut all, &mut marked, 64);
    let note = |at: u32, note: u8| (at, LiveEvent::NoteOn { note, velocity: 100 });
    assert_eq!(all, vec![note(0, 60), note(10, 72), note(20, 62), note(30, 74)]);
    assert_eq!(marked, vec![note(10, 72), note(30, 74)]);
}
