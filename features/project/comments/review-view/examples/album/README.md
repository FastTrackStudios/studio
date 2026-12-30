# Review a mix locally

The album example mounts the shared Session and guest components over an in-memory Drive double. The small top bar belongs to the test fixture. Use invented names and a test password. No link is issued and reloading discards changes.

Build with `cargo build -p review-view --example album --target wasm32-unknown-unknown`. Use the wasm-bindgen CLI matching the workspace lockfile with `--target web` on the example. Mount its module on a page with a `main` element whose ID is `main`. Supply cover.svg and the Session and transparent Studio marks from taste/fasttrackstudio/marks beside that page. Run `bash fixtures.sh <existing temporary folder>` with ffmpeg available and take the four diagnostic signals from the printed directory. The example uses the same short signal repeatedly for each rendition. Play only in a local test harness.

1. In Session publish a mix. The current version moves to previous. A third version displaces the oldest from the link.
2. Choose Share review. Set song selection, comments, versions, lossless, password and end date, then Copy link.
3. Switch to Guest. Check password rejection, open a song, compare while playing, and try Match loudness and Lossless. A seek outside the common bar grid uses seconds.
4. Choose Go offline. Add a name and a range comment, reply and reconnect. Switch to Session to resolve a thread.
5. End or expire the grant while audio is playing. The player must stop. A fresh link starts with no guest notes.

The example controls simulate independent roles in a single page. They provide no access control outside the fixture. Production integration requires Drive authorization, pinned compressed and lossless renders, range reads, a revocation heartbeat, and a separate review before deployment.

## Disposable Drive trial

The separate `guest` example launches the same guest component as FastTrackStudio at `/review/{space}/{grant}`. Use only generated signals and a disposable loopback Drive node with its own Home, account and space. No production credentials or real songs.

* Build `cargo build -p review-view --example guest --target wasm32-unknown-unknown` and use the matching wasm-bindgen CLI as above. Serve the page at `http://localhost:4799/review/…` with absolute module paths. Forward `/studio/api` unchanged to the test node on `127.0.0.1:4798`, preserving cookies and range headers and setting `X-Forwarded-For` to `127.0.0.1`. Disable request logs and caching. Never serve the private configuration, catalogue or bearer.
* In a separate test Session process, set `SESSION_REVIEW_TRIAL` to the absolute path of a private JSON file. Its string fields are `root` (registered empty Home directory), `location` (its Drive ID), `inputs` (the synthetic render directory), `token` (path to the private disposable bearer file), `catalog` (new writable JSON path), `space`, `album` (stable ID) and `title`. Optional fields are `artist` and `artwork` (PNG or JPEG data URL). Keep inputs and private files outside Home. Install ffmpeg with libmp3lame on the test PATH.
* Finish a mono or stereo WAV master render of a saved test song using Whole song, a span or To marker. Choose Review this mix. Publish twice, create a link, and open it in a fresh guest context. Use the guest page for playback. The desktop trial imports public comments while its review sheet is open. The catalogue holds one active link and orders songs by first publication.
* Check the two audio types, bar alignment, offline notes, member replies, resolution and reconnection. Publish again and check that the displaced version is inaccessible to guests while its files remain in Home. End the link during playback. The next heartbeat should clear the player.
