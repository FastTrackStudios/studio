//! The system decoder on the committed test card (tests/fixtures/README.md):
//! the contract's promises on macOS; elsewhere, every call is "no decoder
//! here", typed.

use media::MediaId;
use system_video_decoder::SystemDecoder;
use video_decoder::VideoDecoder;

fn card() -> (SystemDecoder, MediaId) {
    let decoder = SystemDecoder::new();
    decoder.set_folder(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures"));
    (decoder, MediaId::from("card.mp4"))
}

#[cfg(target_os = "macos")]
video_decoder_conformance::suite!(card);

#[cfg(target_os = "macos")]
#[test]
fn the_card_is_what_it_was_made_as() {
    let (decoder, clip) = card();
    let info = decoder.probe(&clip).unwrap();
    assert_eq!(
        (info.rate, info.width, info.height, info.frames, info.has_audio),
        (video::FrameRate::PAL, 64, 36, 25, true)
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn without_a_decoder_every_call_says_so() {
    let (decoder, clip) = card();
    assert!(!SystemDecoder::available());
    assert!(matches!(decoder.probe(&clip), Err(video_decoder::DecodeError::NotAvailable { .. })));
    assert!(matches!(decoder.open(&clip), Err(video_decoder::DecodeError::NotAvailable { .. })));
}
