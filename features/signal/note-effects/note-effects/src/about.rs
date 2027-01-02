//! What each setting does, in a line: `NoteEffect::parameters` carries it, so
//! a face, an agent and the command line read the same words. A number at the
//! end of an id is `#`.

use crate::NoteEffect;

/// What `effect`'s setting `id` does; nothing for one not described, which a
/// test refuses.
pub(crate) fn about(effect: NoteEffect, id: &str) -> &'static str {
    match (effect, id) {
        (NoteEffect::Transpose, "semitones") => "How far every note is moved, in semitones: 12 is an octave.",
        (NoteEffect::Velocity, "bend") => {
            "How played strength becomes sounding strength: over 0 soft playing comes out harder, under 0 softer."
        }
        (NoteEffect::Velocity, "softest") => "How hard the softest note plays.",
        (NoteEffect::Velocity, "hardest") => "How hard the hardest note plays.",
        (NoteEffect::Scale, "root") => "The note the scale starts on.",
        (NoteEffect::Scale, "scale") => "The scale notes are kept to.",
        (NoteEffect::Scale, "outside") => "What happens to a note that isn't in the scale: moved into it, or left out.",
        (NoteEffect::Chord, "voice_#") => "How far from the played note this added note is, in semitones. 0 adds none.",
        (NoteEffect::Chord, "strum") => "How much later each added note plays than the one before.",
        (NoteEffect::Chord, "softer") => "How much softer each added note plays than the one before.",
        (NoteEffect::Length, "by") => "Whether the length is milliseconds or a note value (rate).",
        (NoteEffect::Length, "milliseconds") => "How long every note lasts, while by is Milliseconds.",
        (NoteEffect::Length, "rate") => "How long every note lasts as a note value, while by is Notes.",
        (NoteEffect::Arpeggiator, "pattern") => "The order the held notes play in.",
        (NoteEffect::Arpeggiator, "rate") => "How often a note plays, as a note value.",
        (NoteEffect::Arpeggiator, "octaves") => "Over how many octaves the held notes are repeated.",
        (NoteEffect::Arpeggiator, "gate") => "How long each note lasts against its step: 100 % joins the next, more overlaps it.",
        (NoteEffect::Arpeggiator, "swing") => "How much later every second note plays.",
        (NoteEffect::Arpeggiator, "latch") => "Goes on after the keys are let go, until new ones are played.",
        (NoteEffect::Arpeggiator, "start") => "Whether the steps follow the song's grid or start when a key is played.",
        (NoteEffect::Arpeggiator, "seed") => "Which of the random orders is played, in the random pattern.",
        (NoteEffect::Arpeggiator, "steps") => "How many of the steps are used before they start again.",
        (NoteEffect::Arpeggiator, "step_#") => "How hard this step plays: 0 is a rest.",
        (NoteEffect::Repeat, "rate") => "How often the held notes are struck, as a note value.",
        (NoteEffect::Repeat, "gate") => "How long each note lasts against its step: 100 % joins the next.",
        (NoteEffect::Repeat, "swing") => "How much later every second note plays.",
        (NoteEffect::Repeat, "fade") => "How much softer each repeat is than the one before.",
        (NoteEffect::Echo, "rate") => "Time between the repeats, as a note value.",
        (NoteEffect::Echo, "repeats") => "How many times each note comes again.",
        (NoteEffect::Echo, "fade") => "How much softer each repeat is than the one before.",
        (NoteEffect::Echo, "pitch") => "How far each repeat is moved from the one before, in semitones.",
        (NoteEffect::Random, "late") => "The most a note comes late.",
        (NoteEffect::Random, "velocity") => "The most a note plays louder or softer.",
        (NoteEffect::Random, "chance") => "How likely a note is to play at all.",
        (NoteEffect::Random, "seed") => "Which of the random runs is played: the same number plays the same again.",
        (NoteEffect::Filter, "low_channel") => "Lowest MIDI channel let through.",
        (NoteEffect::Filter, "high_channel") => "Highest MIDI channel let through.",
        (NoteEffect::Filter, "to_channel") => "The MIDI channel the notes go out on. 0 leaves them on their own.",
        (NoteEffect::Filter, "low_key") => "Lowest key let through: 60 is middle C.",
        (NoteEffect::Filter, "high_key") => "Highest key let through: 60 is middle C.",
        (NoteEffect::Filter, "softest") => "Softest note let through.",
        (NoteEffect::Filter, "hardest") => "Hardest note let through.",
        _ => "",
    }
}
