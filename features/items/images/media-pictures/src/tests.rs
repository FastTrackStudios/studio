use std::sync::Arc;
use std::time::Duration;

use image::{Delay, Frame, Rgba, RgbaImage};
use item::ItemId;
use track::TrackId;
use video::FrameRate;
use video_decoder::card;
use video_decoder_fake::FakeDecoder;

use super::*;

const LONG: Duration = Duration::from_secs(20);

/// 10 seconds at 25 frames a second.
fn clip() -> VideoInfo {
    VideoInfo {
        rate: FrameRate::new(25, 1),
        width: 1920,
        height: 1080,
        pixel_aspect: 1.0,
        frames: 250,
        has_audio: false,
    }
}

/// A folder with a file where the video would be, and a decoder that says
/// what's in it.
fn song() -> (tempfile::TempDir, FakeDecoder) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("Media")).unwrap();
    let file = folder.path().join("Media/Clip.mov");
    std::fs::write(&file, "a video").unwrap();
    let decoder = FakeDecoder::new().with(file.to_str().unwrap(), clip());
    (folder, decoder)
}

fn video(offset: f64, rate: f64) -> Item {
    Item {
        offset,
        rate,
        ..VideoItem::new("Media/Clip.mov").item(ItemId(1), TrackId(1), 3.0, 8.0)
    }
}

fn pictures(decoder: &FakeDecoder) -> Pictures {
    Pictures::new(Arc::new(decoder.clone())).unwrap()
}

/// Which frame of the test card a still is.
fn number(image: &ImageData) -> u64 {
    let at = (image.height / 2 * image.width + image.width / 2) as usize * 4;
    let pixel: [u8; 4] = image.data.as_ref()[at..at + 4].try_into().unwrap();
    card::number_of(u32::from_be_bytes(pixel))
}

/// The still `into` seconds in, a second a still, once it's made.
fn settled(pictures: &Pictures, picture: &Picture, into: f64) -> Still {
    for _ in 0..3 {
        match picture.still(into, 1.0, 60.0) {
            Still::Waiting | Still::Meanwhile(_) => assert!(pictures.settle_within(LONG)),
            there => return there,
        }
    }
    panic!("never made")
}

fn shown(pictures: &Pictures, picture: &Picture, into: f64) -> Option<u64> {
    match settled(pictures, picture, into) {
        Still::Made(image) => Some(number(&image)),
        _ => None,
    }
}

#[test]
fn a_videos_stills_are_its_frames_where_they_stand() {
    let (folder, decoder) = song();
    let pictures = pictures(&decoder);
    let whole = pictures.picture(&video(0.0, 1.0), folder.path()).unwrap();
    assert_eq!(
        (whole.aspect(), whole.still(0.0, 1.0, 60.0)),
        (None, Still::Waiting),
        "not looked at yet"
    );
    let before = whole.key();
    for (into, frame) in [(0.0, 0), (1.0, 25), (3.0, 75), (30.0, 249)] {
        assert_eq!(shown(&pictures, &whole, into), Some(frame), "at {into}");
    }
    assert!((whole.aspect().unwrap() - 16.0 / 9.0).abs() < 1e-9);
    assert_ne!(whole.key(), before, "drawn again");
    let Still::Made(image) = whole.still(1.0, 1.0, 60.0) else {
        panic!("made")
    };
    assert_eq!((image.width, image.height), (128, 72));
    // Cut two seconds in, at double speed: two seconds of video a still.
    let cut = pictures.picture(&video(2.0, 2.0), folder.path()).unwrap();
    assert_eq!(shown(&pictures, &cut, 1.0), Some(100));
    assert!(
        decoder.reads().iter().all(|(thread, _)| thread == "media pictures"),
        "never the window's"
    );
}

#[test]
fn close_zooms_and_other_items_draw_the_same_stills() {
    let (folder, decoder) = song();
    let pictures = pictures(&decoder);
    let whole = pictures.picture(&video(0.0, 1.0), folder.path()).unwrap();
    assert_eq!(shown(&pictures, &whole, 1.0), Some(25));
    let made = decoder.reads().len();
    for (into, every) in [(1.0, 1.0), (1.4, 1.4), (1.9, 1.9)] {
        assert!(matches!(whole.still(into, every, 60.0), Still::Made(_)), "{every}");
    }
    let later = pictures.picture(&video(1.0, 1.0), folder.path()).unwrap();
    assert!(matches!(later.still(0.5, 1.0, 60.0), Still::Made(_)));
    assert_eq!(decoder.reads().len(), made);
    // Taller: the one there is meanwhile, then its own.
    let Still::Meanwhile(image) = whole.still(1.0, 1.0, 140.0) else {
        panic!("meanwhile")
    };
    assert_eq!((image.height, number(&image)), (72, 25));
    assert!(pictures.settle_within(LONG));
    assert!(matches!(whole.still(1.0, 1.0, 140.0), Still::Made(image) if image.height == 144));
}

/// The song opened again: every still from the disk, with no decoder.
#[test]
fn stills_are_kept_beside_the_video_until_its_another() {
    let (folder, decoder) = song();
    let file = folder.path().join("Media/Clip.mov");
    {
        let pictures = pictures(&decoder);
        let picture = pictures.picture(&video(0.0, 1.0), folder.path()).unwrap();
        for into in [0.0, 1.0, 2.0] {
            assert!(shown(&pictures, &picture, into).is_some());
        }
    }
    let kept = folder.path().join("Media/Peaks/Clip.mov.sessionthumbs");
    assert!(kept.is_file());
    let opened = |wanted: [Option<u64>; 3]| {
        let nothing = FakeDecoder::new();
        let pictures = pictures(&nothing);
        let picture = pictures.picture(&video(0.0, 1.0), folder.path()).unwrap();
        let found = [0.0, 1.0, 2.0].map(|into| shown(&pictures, &picture, into));
        assert_eq!(found, wanted);
        assert!(nothing.reads().is_empty());
    };
    opened([Some(0), Some(25), Some(50)]);
    // Cut short in its last still, as a crash leaves it: the rest stands.
    let bytes = std::fs::read(&kept).unwrap();
    std::fs::write(&kept, &bytes[..bytes.len() - 9]).unwrap();
    let left = kept::Kept::open(&file);
    assert_eq!(
        [0, 25, 50]
            .map(|frame| left.still(72, frame).is_some())
            .iter()
            .filter(|there| **there)
            .count(),
        2
    );
    // Another video under its name: none of them.
    std::fs::write(&file, "another video").unwrap();
    opened([None; 3]);
    assert_eq!(std::fs::read(&file).unwrap(), b"another video", "never written to");
}

#[test]
fn a_file_that_isnt_here_is_said_and_looked_at_again_when_it_arrives() {
    let (folder, decoder) = song();
    let file = folder.path().join("Media/Clip.mov");
    std::fs::remove_file(&file).unwrap();
    let nothing = FakeDecoder::new();
    let pictures = pictures(&nothing);
    let picture = pictures.picture(&video(0.0, 1.0), folder.path()).unwrap();
    assert_eq!(settled(&pictures, &picture, 0.0), Still::Never);
    assert!(picture.never());
    drop(nothing.with(file.to_str().unwrap(), clip()));
    std::fs::write(&file, "it's here").unwrap();
    assert_eq!(picture.aspect(), None, "looked at again");
    assert_eq!(shown(&pictures, &picture, 1.0), Some(25));
    // A damaged frame is one still missing.
    let broken = FakeDecoder::new().with(file.to_str().unwrap(), clip()).broken_at(75);
    let pictures = self::pictures(&broken);
    let picture = pictures.picture(&video(0.0, 1.0), folder.path()).unwrap();
    assert_eq!(
        (shown(&pictures, &picture, 3.0), shown(&pictures, &picture, 4.0)),
        (None, Some(100))
    );
    drop(decoder);
}

/// A picture of one colour, `n` in its red.
fn plain(n: u8) -> RgbaImage {
    RgbaImage::from_pixel(64, 32, Rgba([n, 0, 0, 255]))
}

fn image_of(name: &str) -> Item {
    ImageItem::new(format!("Media/{name}")).item(ItemId(2), TrackId(1), 0.0, 10.0)
}

fn red(still: &Still) -> u8 {
    match still {
        Still::Made(image) => image.data.as_ref()[0],
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_still_image_is_itself_all_along_and_a_photo_the_right_way_up() {
    let (folder, decoder) = song();
    plain(200).save(folder.path().join("Media/Cover.png")).unwrap();
    let pictures = pictures(&decoder);
    let picture = pictures.picture(&image_of("Cover.png"), folder.path()).unwrap();
    let first = settled(&pictures, &picture, 0.0);
    assert_eq!(
        (red(&first), &picture.still(7.0, 1.0, 60.0)),
        (200, &first),
        "one picture, one texture"
    );
    assert_eq!((picture.aspect(), picture.moving_fps()), (Some(2.0), 0.0));
    let about = info(&folder.path().join("Media/Cover.png")).unwrap();
    assert_eq!((about.width, about.height, about.length()), (64, 32, image_item::STILL_SECONDS));
    std::fs::write(folder.path().join("Media/Notes.png"), "not a picture").unwrap();
    assert!(info(&folder.path().join("Media/Notes.png")).is_err());
    let notes = pictures.picture(&image_of("Notes.png"), folder.path()).unwrap();
    assert_eq!(settled(&pictures, &notes, 0.0), Still::Never);
}

/// Forty frames of a tenth of a second, each its number in red: at most
/// sixteen kept, spread over the four seconds, going round.
#[test]
fn an_animated_gif_goes_round_in_at_most_sixteen_frames() {
    let (folder, decoder) = song();
    let file = folder.path().join("Media/Loop.gif");
    let mut encoder = image::codecs::gif::GifEncoder::new(std::fs::File::create(&file).unwrap());
    for n in 0..40 {
        let frame = Frame::from_parts(plain(n * 6), 0, 0, Delay::from_numer_denom_ms(100, 1));
        encoder.encode_frame(frame).unwrap();
    }
    drop(encoder);
    let read = picture::read(&file, 72).unwrap();
    assert!((8..=MOST_FRAMES).contains(&read.frames.len()), "{}", read.frames.len());
    assert!((read.info.seconds - 4.0).abs() < 1e-6 && read.frames.last().unwrap().0 > 3.0);
    let pictures = pictures(&decoder);
    let picture = pictures.picture(&image_of("Loop.gif"), folder.path()).unwrap();
    for (into, about) in [(0.0, 0), (2.0, 120), (3.9, 230), (4.0, 0), (6.0, 120)] {
        let shown = i32::from(red(&settled(&pictures, &picture, into)));
        assert!((shown - about).abs() <= 26, "at {into}: {shown}, not {about}");
    }
    assert_eq!(picture.moving_fps(), MOVING_FPS);
}

#[test]
fn an_animated_png_goes_round_and_a_plain_one_stands() {
    let (folder, _) = song();
    let file = folder.path().join("Media/Loop.png");
    let mut encoder = png::Encoder::new(std::fs::File::create(&file).unwrap(), 64, 32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_animated(3, 0).unwrap();
    encoder.set_frame_delay(1, 4).unwrap();
    let mut writer = encoder.write_header().unwrap();
    for n in [10, 20, 30] {
        writer.write_image_data(&plain(n)).unwrap();
    }
    writer.finish().unwrap();
    let read = picture::read(&file, 72).unwrap();
    let frames: Vec<(f64, u8)> = read.frames.iter().map(|(at, small)| (*at, small.rgba[0])).collect();
    assert_eq!(frames, [(0.0, 10), (0.25, 20), (0.5, 30)]);
    assert_eq!(read.info.seconds, 0.75);
}

#[test]
fn an_item_of_another_kind_has_no_picture() {
    let (folder, decoder) = song();
    let sound = Item::new(ItemId(1), TrackId(1), "audio", 0.0, 1.0);
    assert!(pictures(&decoder).picture(&sound, folder.path()).is_none());
}
