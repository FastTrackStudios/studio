//! The lights of buttons that run a show's actions: lit by what the show
//! does now, and flashing with the beat while a move that button asked for
//! is still to land.

use action_call::{Call, Value};
use setlist::MoveTo;

/// The show as its buttons' lights say it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Show {
    /// Where the song is, seconds.
    pub seconds: f64,
    pub playing: bool,
    pub recording: bool,
    pub looping: bool,
    pub metronome: bool,
    /// A song rolls on into the next.
    pub live: bool,
    pub vamping: bool,
    pub pad: bool,
    /// The move that's to land.
    pub queued: Option<MoveTo>,
    /// The first half of a beat.
    pub on_the_beat: bool,
}

/// The last move a surface's button asked for, till it lands or another
/// takes its place.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Asked(Option<(Call, Option<MoveTo>)>);

/// Whether `call` asks for a move that's made later.
fn queues(call: &Call) -> bool {
    matches!(
        call.name.as_str(),
        "perform.jump_to_section"
            | "perform.next_section"
            | "perform.previous_section"
            | "perform.repeat_section"
            | "perform.skip_section"
            | "perform.stop_set_at"
    )
}

impl Asked {
    pub(crate) fn note(&mut self, call: &Call) {
        if queues(call) {
            self.0 = Some((call.clone(), None));
        }
    }

    /// `queued` is what's to land now.
    pub(crate) fn sees(&mut self, queued: Option<&MoveTo>) {
        let Some((_, to)) = &mut self.0 else { return };
        match (&to, queued) {
            (None, Some(queued)) => *to = Some(queued.clone()),
            (Some(was), queued) if Some(was) != queued => self.0 = None,
            _ => {}
        }
    }
}

impl Show {
    /// Whether the button that runs `call` is lit; none for one with
    /// nothing to say.
    pub(crate) fn lights(&self, call: &Call, asked: &Asked) -> Option<bool> {
        let on = |name: &str| match call.args.get(name) {
            Some(Value::Bool(on)) => Some(*on),
            _ => None,
        };
        Some(match call.name.as_str() {
            "transport.play" | "perform.play_setlist" | "command.play" | "command.play_stop" | "command.play_pause" => self.playing,
            "transport.stop" | "perform.stop_setlist" | "command.stop" => !self.playing,
            "transport.set_looping" => self.looping == on("on")?,
            "transport.set_metronome" => self.metronome == on("on")?,
            "command.toggle_recording" => self.recording,
            "command.toggle_repeat" => self.looping,
            "command.toggle_metronome" => self.metronome,
            "perform.set_live" => self.live == on("on")?,
            "perform.vamp_section" | "perform.release_vamp" => self.vamping,
            "perform.start_pad" => self.pad,
            "perform.stop_pad" => !self.pad,
            "perform.cancel_queued" => self.queued.is_some(),
            _ if queues(call) => self.on_the_beat && self.is_queued(call, asked),
            _ => return None,
        })
    }

    /// Whether `call` is the move that's to land.
    fn is_queued(&self, call: &Call, asked: &Asked) -> bool {
        let Some(queued) = &self.queued else { return false };
        if let Asked(Some((asked, _))) = asked {
            return asked == call;
        }
        // Asked for on a screen: the button that names where it goes.
        match (queued, call.name.as_str()) {
            (MoveTo::Section { section, .. }, "perform.jump_to_section") => call.args.get("section") == Some(&Value::Uint(*section)),
            (MoveTo::Stop { .. }, "perform.stop_set_at") => true,
            _ => false,
        }
    }
}
