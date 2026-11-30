# media-streaming

Songs whose recordings stream in from elsewhere (a library, a share link,
another engine): how far along each is (`SongStream`, `StreamState`), what
this device hears them from (`StreamQuality`: proxies only by default, or
full resolution), whether they're heard by their stems (`Hearing`), and
making a song ready to share (`Prepare`, `Prepared`, `proxy_path`). The
`Streaming` service answers `StreamingAction`; `media-streaming-fake` keeps
its promises (`media-streaming-conformance`).

From old Studio's `SESSION_STREAMS`, `SESSION_STREAM_QUALITY`,
`SESSION_MULTITRACKS` and `SESSION_PREPARE` (`6985ad98f`).

## Wiring

Not document state: the quality is this device's preference, the streams
are the engine's. The action table gets a `Streaming("streaming", …)` entry:
`read_streams` and `read_stream_quality` (Reads), `set_stream_quality`,
`load_multitracks`, `prepare_for_sharing` (Changes); `Refusal` gets
`Streaming(StreamingError)`; the engine runs them on a `StreamingRef`
wrapped in `architect::Traced`. A real implementation (from
`engine-runtime/src/client/stream_*`) runs
`media_streaming_conformance::suite!`. See
`features/project/WIRING-remaining.md`.
