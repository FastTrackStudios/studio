//! What every [`Streaming`] promises. Each implementation runs them with
//! `media_streaming_conformance::suite!(<make one>)` in a test, where
//! making one takes the songs it streams (as [`SongStream::new`] makes
//! them: a song, its folder, its recordings).

use media_streaming::{Arrival, Prepare, SongStream, StreamQuality, Streaming, StreamingError};

fn arrival(path: &str, bytes: u64, arrived: u64) -> Arrival {
    Arrival {
        path: path.into(),
        bytes,
        arrived,
    }
}

fn songs() -> Vec<SongStream> {
    vec![
        SongStream::new(
            "Holy Forever",
            "Songs/Holy Forever",
            vec![
                arrival("Media/Proxies/Kick.ogg", 100, 100),
                arrival("Media/Proxies/Bass.ogg", 100, 20),
            ],
        ),
        SongStream::new("Same God", "Songs/Same God", vec![arrival("Media/Proxies/Keys.ogg", 50, 0)]),
    ]
}

/// The quality is proxies until set, then what was set.
pub fn it_keeps_the_quality_set<S: Streaming>(new: impl Fn(Vec<SongStream>) -> S) {
    let streaming = new(songs());
    assert_eq!(streaming.quality(), StreamQuality::Proxies);
    assert_eq!(streaming.set_quality(StreamQuality::Full), StreamQuality::Full);
    assert_eq!(streaming.quality(), StreamQuality::Full);
}

/// Every song is listed, or the one asked for (none for a song it doesn't
/// stream), its recordings least arrived first, `top` of them.
pub fn it_lists_its_songs_least_arrived_first<S: Streaming>(new: impl Fn(Vec<SongStream>) -> S) {
    let streaming = new(songs());
    assert_eq!(streaming.streams(None, None).len(), 2);
    let one = streaming.streams(Some("Holy Forever".into()), Some(1));
    assert_eq!(one.len(), 1);
    let paths: Vec<&str> = one[0].recordings.iter().map(|recording| recording.path.as_str()).collect();
    assert_eq!(paths, ["Media/Proxies/Bass.ogg"]);
    assert!(streaming.streams(Some("No Such Song".into()), None).is_empty());
}

/// Once asked, streamed songs are heard by their stems.
pub fn it_hears_stems_once_asked<S: Streaming>(new: impl Fn(Vec<SongStream>) -> S) {
    assert!(new(songs()).load_multitracks().stems);
}

/// Prepare refuses an empty path and one that isn't a song; a song's
/// folder is prepared as that song.
pub fn it_prepares_by_the_rule<S: Streaming>(new: impl Fn(Vec<SongStream>) -> S) {
    let streaming = new(songs());
    let prepare = |path: &str| Prepare {
        path: path.into(),
        reference: false,
    };
    assert_eq!(streaming.prepare(prepare("")), Err(StreamingError::NoPath));
    assert_eq!(
        streaming.prepare(prepare("Nowhere/At All")),
        Err(StreamingError::NotASong {
            path: "Nowhere/At All".into()
        })
    );
    let prepared = streaming.prepare(prepare("Songs/Same God")).expect("a song's folder");
    assert_eq!(prepared.len(), 1);
    assert_eq!(prepared[0].folder, "Songs/Same God");
}

/// Every promise above as a `#[test]` of its own, in a module called `conformance`.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The streaming contract's promises (`media-streaming-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn it_keeps_the_quality_set() {
                $crate::it_keeps_the_quality_set($new);
            }

            #[test]
            fn it_lists_its_songs_least_arrived_first() {
                $crate::it_lists_its_songs_least_arrived_first($new);
            }

            #[test]
            fn it_hears_stems_once_asked() {
                $crate::it_hears_stems_once_asked($new);
            }

            #[test]
            fn it_prepares_by_the_rule() {
                $crate::it_prepares_by_the_rule($new);
            }
        }
    };
}
