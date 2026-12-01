//! The fake decoder keeps the contract's promises.

use video::FrameRate;
use video_decoder_fake::FakeDecoder;
use video_item::VideoInfo;

video_decoder_conformance::suite!(|| {
    let info = VideoInfo {
        rate: FrameRate::PAL,
        width: 64,
        height: 36,
        pixel_aspect: 1.0,
        frames: 25,
        has_audio: false,
    };
    (FakeDecoder::new().with("card.mov", info), media::MediaId::from("card.mov"))
});
