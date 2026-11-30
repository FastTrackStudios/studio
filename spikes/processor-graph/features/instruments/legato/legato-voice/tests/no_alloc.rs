architect::rt::count_allocations!();

use legato_voice::LegatoVoice;
use midi::{Midi, MidiEvent};
use processor::{Format, Rig};
use time::{Block, SampleRate};

#[test]
fn processing_never_touches_the_allocator() {
    let format = Format { max_frames: 256, channels: 2, events: 16 };
    let mut voice = LegatoVoice::new(480);
    let mut rig = Rig::new(&voice, &format);
    architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, 256, SampleRate(48_000));
        for n in 0..20_000u32 {
            if let Some(notes) = rig.input::<Midi>(0) {
                notes.clear();
                notes.push(MidiEvent::note_on(n % 256, 0, 60, 100));
            }
            rig.run(&mut voice, &block);
            block = block.next();
        }
    });
}
