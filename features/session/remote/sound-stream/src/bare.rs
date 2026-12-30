//! Between a page and its loudspeaker (an `AudioWorklet`), which have no
//! memory in common: a packet as plain numbers, nothing packed, and what was
//! heard as numbers back.

use crate::{Counts, Moment, Packet, Place};

/// `packet`'s bytes: its clock and how many places it has, each place, then
/// its samples. All little-endian, as wasm's memory is.
#[must_use]
pub fn written(packet: &Packet) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + packet.places.len() * 24 + packet.samples.len() * 4);
    out.extend(packet.clock.to_le_bytes());
    out.extend((packet.places.len() as u64).to_le_bytes());
    for place in &packet.places {
        out.extend(place.clock.to_le_bytes());
        out.extend(place.position.to_le_bytes());
        out.extend(place.rate.to_le_bytes());
    }
    packet.samples.iter().for_each(|sample| out.extend(sample.to_le_bytes()));
    out
}

/// The packet `bytes` are; none when they aren't one.
#[must_use]
pub fn read(bytes: &[u8]) -> Option<Packet> {
    let (words, _) = bytes.as_chunks::<8>();
    let [clock, count, rest @ ..] = words else { return None };
    let count = usize::try_from(u64::from_le_bytes(*count)).ok()?;
    let places = rest.get(..count.checked_mul(3)?)?.as_chunks::<3>().0.iter();
    let places = places.map(|[clock, position, rate]| Place {
        clock: u64::from_le_bytes(*clock),
        position: f64::from_le_bytes(*position),
        rate: f64::from_le_bytes(*rate),
    });
    let (samples, []) = bytes[16 + count * 24..].as_chunks::<4>() else {
        return None;
    };
    Some(Packet {
        clock: u64::from_le_bytes(*clock),
        places: places.collect(),
        samples: samples.iter().map(|sample| f32::from_le_bytes(*sample)).collect(),
    })
}

/// How many numbers [`heard`] is.
pub const HEARD: usize = 15;

/// What was heard as numbers a page can take: frames fit in them for longer
/// than anyone listens.
#[must_use]
pub fn heard(moment: Option<Moment>, (counts, held): (Counts, usize)) -> [f64; HEARD] {
    let is = f64::from(u8::from(moment.is_some()));
    let moment = moment.unwrap_or_default();
    let whole = [
        counts.played,
        counts.late,
        counts.breaks,
        counts.trimmed,
        counts.padded,
        counts.repeated,
        counts.skipped,
        counts.lost,
        held as u64,
        counts.buffer,
    ]
    .map(|number| number as f64);
    let [played, late, breaks, trimmed, padded, repeated, skipped, lost, held, buffer] = whole;
    let (here, clock) = (moment.here as f64, moment.clock as f64);
    [
        is,
        here,
        clock,
        moment.position,
        moment.rate,
        played,
        late,
        breaks,
        trimmed,
        padded,
        repeated,
        skipped,
        lost,
        held,
        buffer,
    ]
}

/// The same, read.
#[must_use]
pub fn hear(numbers: [f64; HEARD]) -> (Option<Moment>, Counts, usize) {
    let [is, here, clock, position, rate, rest @ ..] = numbers;
    let [played, late, breaks, trimmed, padded, repeated, skipped, lost, held, buffer] = rest.map(|number| number as u64);
    let moment = (is != 0.0).then_some(Moment {
        here: here as u64,
        clock: clock as u64,
        position,
        rate,
    });
    let counts = Counts {
        played,
        late,
        breaks,
        trimmed,
        padded,
        repeated,
        skipped,
        lost,
        held,
        buffer,
    };
    (moment, counts, held as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packet_and_what_was_heard_come_through_bit_for_bit() {
        let packet = Packet {
            clock: 9_000_000_123,
            places: vec![
                Place {
                    clock: 9_000_000_123,
                    position: 1.25,
                    rate: 1.0,
                },
                Place {
                    clock: 9_000_000_125,
                    position: 0.0,
                    rate: 0.0,
                },
            ],
            samples: vec![0.1, -0.2, f32::MIN_POSITIVE, 1.5],
        };
        assert_eq!(read(&written(&packet)), Some(packet.clone()));
        let silent = Packet {
            places: Vec::new(),
            samples: Vec::new(),
            ..packet.clone()
        };
        assert_eq!(read(&written(&silent)), Some(silent));
        let mut cut = written(&packet);
        cut.pop();
        assert_eq!((read(&cut), read(&[]), read(&[255; 32])), (None, None, None));

        let moment = Moment {
            here: 48_000,
            clock: 9_000_000_123,
            position: 77.5,
            rate: 1.0,
        };
        let counts = Counts {
            held: 480,
            buffer: 960,
            played: 5,
            late: 1,
            breaks: 2,
            trimmed: 3,
            padded: 4,
            repeated: 6,
            skipped: 7,
            lost: 8,
        };
        assert_eq!(hear(heard(Some(moment), (counts, 480))), (Some(moment), counts, 480));
        assert_eq!(hear(heard(None, (counts, 0))).0, None);
    }
}
