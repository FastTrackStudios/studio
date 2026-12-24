//! Which note is meant, and how fast the voice is brought to it.

/// The voice has to be this much nearer another note, in semitones, before
/// that's the one meant: a wide vibrato between two notes doesn't flicker.
const STAYS: f64 = 0.15;
/// Sung this long a note is held, and Humanise begins; and is all there
/// after as long again. Seconds.
const HELD: f64 = 0.12;
/// How much slower Humanise makes the longest notes at most, in seconds.
const SLOWEST: f64 = 0.35;

/// What the singer is brought to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aim {
    /// The notes there are, C first.
    pub notes: [bool; 12],
    /// Seconds until most of the way to the note (63%); none is at once.
    pub speed: f64,
    /// 0 to 1: how much slower long notes are brought in, so they keep
    /// their own movement.
    pub humanise: f64,
    /// 0 to 1: how much of the way.
    pub amount: f64,
    /// Where A4 is, in Hz.
    pub reference: f64,
}

/// Where the voice is, and where it's brought.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bent {
    /// Note numbers with a fraction.
    pub sung: f64,
    pub note: i32,
    /// Semitones the voice is moved by now.
    pub by: f64,
}

#[derive(Default)]
pub struct Retune {
    note: Option<i32>,
    held: f64,
    by: f64,
}

impl Retune {
    /// Nobody sings: the next note starts afresh.
    pub fn rest(&mut self) {
        *self = Retune::default();
    }

    /// The voice was heard at `hz`, `seconds` after the last time.
    pub fn hear(&mut self, hz: f64, seconds: f64, aim: &Aim) -> Bent {
        let sung = 69.0 + 12.0 * (hz / aim.reference).log2();
        let Some(near) = nearest(sung, &aim.notes) else {
            self.rest();
            return Bent { sung, note: sung.round() as i32, by: 0.0 };
        };
        let away = |note: i32| (sung - f64::from(note)).abs();
        let allowed = |note: i32| aim.notes[note.rem_euclid(12) as usize];
        let note = self.note.filter(|&note| allowed(note) && away(note) < away(near) + STAYS).unwrap_or(near);
        self.held = if self.note == Some(note) { self.held + seconds } else { 0.0 };
        self.note = Some(note);
        let slower = aim.humanise * SLOWEST * ((self.held - HELD) / HELD).clamp(0.0, 1.0);
        let speed = aim.speed + slower;
        let wanted = (f64::from(note) - sung) * aim.amount;
        let part = if speed <= 0.0 { 1.0 } else { 1.0 - (-seconds / speed).exp() };
        self.by += (wanted - self.by) * part;
        Bent { sung, note, by: self.by }
    }
}

fn nearest(sung: f64, notes: &[bool; 12]) -> Option<i32> {
    let middle = sung.round() as i32;
    (middle - 6..=middle + 6)
        .filter(|note| notes[note.rem_euclid(12) as usize])
        .min_by(|a, b| (sung - f64::from(*a)).abs().total_cmp(&(sung - f64::from(*b)).abs()))
}
