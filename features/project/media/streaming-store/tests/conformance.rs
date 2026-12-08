//! The streaming store's promises: a store over fakes, its songs as given.

use std::sync::Arc;

media_streaming_conformance::suite!(|songs| {
    streaming_store::StreamingStore::new(
        std::env::temp_dir().join("streaming-store-conformance"),
        Arc::new(media::FakeMediaStore::new()),
        Arc::new(media::FakePeakStore::new()),
    )
    .with_songs(songs)
});
