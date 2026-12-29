# Working on one view

What a window, a dialog or a panel of Session is made of, which part to use
and the one set of colours and sizes: [`kit/window-parts`](kit/window-parts/README.md).

Open ONE view in a window, with no engine and no other panels, and test it
headless in a few lines. The view code is the same as in `apps/studio`.

| Crate | What it is |
|---|---|
| `bench/view-fixtures` | named projects built from plain values, and the `Desk` that applies a view's edits in memory, with undo |
| `bench/view-shell` | the thin window: one view, a line with its frame rate and the last refusal |
| `bench/view-test` | a view mounted headless in Blitz: gestures in, actions, state, snapshots and render counts out |
| `apps/view-bench` | the binary: a fixture or a session's file |
| `apps/studio/view-bench-join` | the binary joined to a running Studio's session |

## Run one view

```sh
just bench arrangement                       # the `song` fixture
just bench arrangement --fixture stress      # 400 tracks, 4,000 items
just bench mixer --fixture one-track         # also: progress, transport
just bench arrangement --session Song        # a session folder's .session text
just bench arrangement --session song.rpp    # a REAPER project
cargo run -p view-bench -- mixer --headless  # off screen: prints what it drew and its render counts
```

Every edit is applied with the contracts' own rules, so gestures really
change what's drawn. Undo is there too.

**Edit, then run again.** Warm, on THEBATTLESHIP under load, a real one-line
edit takes this long to build (`just bench` builds the crates around the
view at opt-level 0):

| Edit in | Crates rebuilt | `just bench` | plain `cargo build -p view-bench` |
|---|---|---|---|
| `timeline-view` | 3 | ~2.9 s | ~5.0 s |
| `timeline-view-model` | 5 | ~3.4 s | ~8.0 s |

Almost all of that time is compiling `timeline-view` itself (a 1,755-line
RSX file). The commands are in `PERF.md`.

## Drive it from the real session

```sh
just studio                                  # prints: the session is at 127.0.0.1:<port>
just bench-join arrangement 127.0.0.1:<port>
```

The bench joins as one more person. It gets the real project, everyone's
edits as they make them and their selections in their colours. Its own
edits go to everyone, and the engine plays them. It links no engine.

It doesn't show the engine's playhead or meters yet, because the session
doesn't carry them. The playhead is the bench's own.

## Add a fixture

In `bench/view-fixtures/src/lib.rs`: write a function that returns
`built("name", &actions, timeline)`. The actions are the contracts' own,
applied to an empty project, so a fixture can never hold something the
project refuses. Then add a line to `named` and the name to `NAMES`. Put the
ids a test needs in a `pub mod` beside it, the way `song::BASS` is.

## Write a gesture test

Add `view-test`, `view-fixtures` and `view-shell` to `[dev-dependencies]`.
Then, as in `ui/bench/view-test/src/tests/gestures.rs`:

```rust
let mut view = Mounted::new(View::Arrangement, view_fixtures::song());
let (from, to) = (view.at(2.0, song::BASS), view.at(5.0, song::BASS));
view.drag(from, to);                                   // or click, down/move_to/up, key("s"), hold(Modifiers::CONTROL).wheel(at, -1.0)
assert_eq!(view.applied(), [Edit::Project(ItemAction::MoveItem { .. }.into())]);  // what it sent
assert_eq!(view.project().items.get(song::BASS_INTRO).map(|i| i.position), Some(3.0));  // the project after
assert_eq!(view.rendered(|v| { v.drag(from, to); }), [("view", 1)]);  // what re-rendered
```

- `view.at(seconds, track)` is that time on that track's lane.
  `view.find("data-…", value)` gives any element's box.
- Events go through Blitz's own event driver: hit-testing, bubbling and the
  view's handlers, as in the window.
- Give an element a `data-` attribute when a test needs to find it
  (`data-track`, `data-item`, `data-ruler`, `data-lanes`, `data-comp-area`).

## Snapshots

```rust
view_test::assert_snapshot("song-arrangement", &view.tree());     // elements with data- or text, with positions
view_test::assert_pixels("song-arrangement", view.pixels(), 0.01); // drawn on the CPU; 1% of pixels may differ
```

They're stored in the testing crate's `tests/snapshots/`. A missing one is
written the first time. When one differs, the test fails with the lines
that changed (or how many pixels, and where, with the new picture written
beside the old as `.new.png`). To take the new ones:

```sh
UPDATE_SNAPSHOTS=1 cargo test -p timeline-view --test gestures
```

Text is drawn in one bundled font (FreeSans), a page's and an inline SVG's
alike, so snapshots are the same on every machine.
