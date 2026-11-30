# render

What a render request is (`RenderRequest`), where a whole song starts and
ends, the files a request makes (`plan`), a render's progress
(`RenderState`) and the loudness measured. And **listening**
(`listening.rs`): rendering only what feeds a point of the mix and
measuring it (`Listen`, `Figures`), a drum piece's hits and its mics'
alignment (`ListenHits`, `AlignMics`, `choose_fix`), measuring the whole
mix (`MeasureMix`, `balance`, `section_contents`), live taps (`LiveTaps`),
the listen cache, and a track's own samples and peaks: the `ListenAction`
requests and the `Listening` service. `render-fake` keeps the service's
promises (`render-conformance`).

## Wiring

Listening is not document state (taps and the cache are the engine's). The
action table gets a `Listen("listen", render::ListenAction, …)` entry, every
action `Reads`; `Refusal` gets `Listen(ListenError)`; the engine checks each
request (`ListenAction::check`) and runs it on a `ListeningRef` wrapped in
`architect::Traced`. The engine's implementation (from `engine-listen`) runs
`render_conformance::suite!`. See `features/project/WIRING-remaining.md`.
