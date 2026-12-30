use super::{Dice, mix};
use crate::{
    Depth, Packet, Place, StreamError,
    message::{From, Home, Listener, VERSION},
};

fn packet() -> Packet {
    let place = |clock, position, rate| Place { clock, position, rate };
    Packet {
        clock: 1 << 40,
        places: vec![place(1 << 40, 96_000.25, 1.0), place((1 << 40) + 239, 0.0, 0.0)],
        samples: mix(240),
    }
}

/// A message without its length, which must be right.
fn unframed(bytes: &[u8]) -> &[u8] {
    let (length, rest) = bytes.split_first_chunk::<4>().expect("a length");
    assert_eq!(u32::from_le_bytes(*length) as usize, rest.len());
    rest
}

#[test]
fn every_message_comes_back_as_it_was_said() {
    for home in [
        Home::Opened { rate: 48_000 },
        Home::Sound(packet()),
        Home::Clock {
            number: 9,
            clock: u64::MAX,
        },
    ] {
        let mut bytes = Vec::new();
        home.write(Depth::Float, &mut bytes);
        assert_eq!(Home::read(unframed(&bytes)), Ok(home));
    }
    for listener in [
        Listener::Send {
            depth: Depth::Bits24,
            from: From::default(),
        },
        Listener::Send {
            depth: Depth::Float,
            from: From {
                back_ms: 1_500,
                since: u64::MAX,
            },
        },
        Listener::Asked { number: u32::MAX },
        Listener::Heard { clock: 12 },
        Listener::Report(crate::message::Report {
            breaks: 1,
            late: u64::MAX,
            repeated: 3,
            skipped: 4,
            held: 5,
            buffer: 6,
            sounding: true,
        }),
    ] {
        let mut bytes = Vec::new();
        listener.write(&mut bytes);
        assert!(unframed(&bytes).len() <= Listener::MOST_BYTES);
        assert_eq!(Listener::read(unframed(&bytes)), Ok(listener));
    }
}

#[test]
fn another_version_is_refused_by_name() {
    let theirs = VERSION + 1;
    let refused = StreamError::Version { theirs, ours: VERSION };
    assert_eq!(Listener::read(&[0, theirs, 0]), Err(refused));
    assert_eq!(Home::read(&[0, theirs, 0, 0, 0, 0]), Err(refused));
}

#[test]
fn a_message_that_isnt_one_is_refused() {
    for bytes in [
        &[][..],
        &[3],
        &[0],
        &[0, VERSION, 2],
        &[0, VERSION, 0],
        &[1, 0, 0],
        &[2, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    ] {
        assert!(Listener::read(bytes).is_err(), "{bytes:?}");
    }
    let mut good = Vec::new();
    Home::Sound(packet()).write(Depth::Bits24, &mut good);
    let good = unframed(&good);
    let mut dice = Dice(11);
    for _ in 0..4_000 {
        let mut bytes = good.to_vec();
        let at = dice.roll() as usize % 50;
        bytes[at] = dice.roll() as u8;
        if let Ok(Home::Sound(packet)) = Home::read(&bytes) {
            assert!(
                packet
                    .places
                    .iter()
                    .all(|place| (packet.clock..packet.end()).contains(&place.clock) && place.position.is_finite())
            );
        }
    }
}
