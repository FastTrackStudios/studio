//! The outlet keeps what it's sent, stamped with its clock frame, and a
//! display asking at a clock frame gets the frame in effect then.

use processor::{Format, Rig};
use time::{Block, SampleRate};
use video::{FrameEvent, FrameHandle, Video};
use video_outlet::{KEPT, VideoOutlet};

#[test]
fn a_display_gets_the_frame_in_effect_at_what_is_heard() {
    let (showing, mut outlet) = VideoOutlet::pair();
    let format = Format {
        max_frames: 512,
        channels: 0,
        events: 8,
    };
    let mut rig = Rig::new(&outlet, &format);
    assert_eq!(showing.at(0), None, "nothing sent yet");
    let mut block = Block::new(1_000, 512, SampleRate::constant(48_000));
    // Frame 7 from clock frame 1,000, frame 8 from 1,300.
    rig.clear_inputs(512);
    rig.input::<Video>(0).unwrap().push(FrameEvent {
        offset: 0,
        frame: FrameHandle(7),
    });
    rig.input::<Video>(0).unwrap().push(FrameEvent {
        offset: 300,
        frame: FrameHandle(8),
    });
    rig.run(&mut outlet, &block);
    assert_eq!(
        [
            showing.at(999),
            showing.at(1_000),
            showing.at(1_299),
            showing.at(1_300),
            showing.at(9_999)
        ],
        [
            None,
            Some(FrameHandle(7)),
            Some(FrameHandle(7)),
            Some(FrameHandle(8)),
            Some(FrameHandle(8))
        ]
    );
    // Many more blocks: it keeps the last `KEPT`, the newest in effect.
    for n in 0..100_u32 {
        block = block.next();
        rig.clear_inputs(512);
        rig.input::<Video>(0).unwrap().push(FrameEvent {
            offset: 0,
            frame: FrameHandle(100 + n),
        });
        rig.run(&mut outlet, &block);
    }
    assert_eq!(showing.latest(), Some(FrameHandle(199)));
    assert_eq!(showing.at(1_300), None, "long gone from the ring");
    let kept_from = block.start - 512 * (KEPT as u64 - 1);
    assert_eq!(showing.at(kept_from), Some(FrameHandle(199 - (KEPT as u32 - 1))));
    assert_eq!(showing.sent(), 102);
}
