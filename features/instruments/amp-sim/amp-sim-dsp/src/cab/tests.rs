use super::*;

architect::rt::count_allocations!();

fn fixture() -> Vec<u8> {
    let mut bytes = b"CAB1".to_vec();
    for n in [48000u32, 2, 2, 2, 2] {
        bytes.extend(n.to_le_bytes());
    }
    for model in [1., 2.] {
        for y in [0., 1.] {
            for x in [0., 1.] {
                for n in [y * 2., model * (1. + x * y), x + y] as [f32; 3] {
                    bytes.extend(n.to_le_bytes());
                }
            }
        }
    }
    bytes
}

const MIC: Mic = Mic {
    model: 0,
    position: 0.25,
    distance: 0.75,
    gain: 1.,
};

#[test]
fn held_out_mixture_and_travel() {
    let cab = Cabinet::read(&fixture(), 48000).unwrap();
    let pair = [
        MIC,
        Mic {
            model: 1,
            gain: -0.25,
            ..MIC
        },
    ];
    let mut moving = cab.moving(&pair, false);
    let mut samples = [1., 0., 0., 0.];
    moving.process(&mut samples);
    assert_eq!(samples, [0.59375, 0.75, 0., 0.]);
    let mut stereo = [1., 1., 0., 0., 0., 0., 0., 0.];
    cab.snapshot(&pair, true).process_interleaved(&mut stereo);
    assert_eq!(stereo, [0., 0., 0.296875, 0.296875, 0.671875, 0.671875, 0.375, 0.375]);
}

#[test]
fn interrupted_moves_preserve_history_without_allocating() {
    let cab = Cabinet::read(&fixture(), 48000).unwrap();
    let mut moving = cab.moving(&[], false);
    let mut last = 0.;
    architect::rt::assert_no_alloc(|| {
        for i in 0..12 {
            moving.move_to(
                &[Mic {
                    gain: if i % 2 == 0 { -1. } else { 1. },
                    ..MIC
                }],
                true,
            );
            let mut block = [1.; 128];
            moving.process(&mut block);
            for y in block {
                assert!((y - last).abs() < 0.01);
                last = y;
            }
        }
        let mut end = [1.; 480];
        moving.process(&mut end);
        assert_eq!(end[479], 2.1875);
    });
}

#[test]
fn rejects_incomplete_mismatched_or_invalid_recordings() {
    let mut data = fixture();
    for n in 0..data.len() {
        assert!(Cabinet::read(&data[..n], 48000).is_none());
    }
    assert!(Cabinet::read(&data, 44100).is_none());
    data[24..28].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(Cabinet::read(&data, 48000).is_none());
}

#[test]
fn resident_cabinets_share_the_live_budget_and_release_it() {
    use realtime_thread::resident::{Budget, preparing};
    let budget = Budget::new(1024 * 1024);
    let cab = Cabinet::read(&fixture(), 48000).unwrap();
    let (fixed, moving) = preparing(Some(budget.clone()), || (cab.snapshot(&[MIC], false), cab.moving(&[MIC], false)));
    assert!(moving._resident.is_some());
    drop((moving, fixed));
    assert_eq!(budget.bytes(), 0);
    assert!(cab.moving(&[MIC], false)._resident.is_none());
}
