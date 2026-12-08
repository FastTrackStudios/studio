//! Songs streaming in, as a fetcher tells the store: listed least arrived
//! first, and local once every byte is here.

use std::sync::Arc;

use media_streaming::{Arrival, SongStream, StreamState, Streaming};
use streaming_store::StreamingStore;

#[test]
fn a_song_arriving_byte_by_byte_becomes_local() {
    let store = StreamingStore::new(".", Arc::new(media::FakeMediaStore::new()), Arc::new(media::FakePeakStore::new()));
    let recording = |path: &str| Arrival {
        path: path.into(),
        bytes: 100,
        arrived: 0,
    };
    store.stream_in(SongStream::new(
        "Same God",
        "Songs/Same God",
        vec![recording("Media/Proxies/Keys.ogg"), recording("Media/Proxies/Bass.ogg")],
    ));
    store.arrived("Same God", "Media/Proxies/Keys.ogg", 100);
    let [song] = &store.streams(None, None)[..] else { panic!() };
    assert_eq!(song.recordings[0].path, "Media/Proxies/Bass.ogg", "the least arrived first");
    assert_ne!(song.state, StreamState::Local);
    store.arrived("Same God", "Media/Proxies/Bass.ogg", 250);
    let [song] = &store.streams(Some("Same God".into()), None)[..] else {
        panic!()
    };
    assert_eq!((song.state, song.arrived()), (StreamState::Local, 200), "no more than it has");
}
