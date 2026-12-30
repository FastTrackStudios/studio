# Review a mix locally

The album example mounts the shared Session and guest components over an in-memory Drive double. The small top bar belongs to the test fixture. Use invented names and a test password. No link is issued and reloading discards changes.

Build with `cargo build -p review-view --example album --target wasm32-unknown-unknown`. Use the wasm-bindgen CLI matching the workspace lockfile with `--target web` on the example. Mount its module on a page with a `main` element whose ID is `main`. Supply cover.svg and the Session and transparent Studio marks from taste/fasttrackstudio/marks beside that page. Run `bash fixtures.sh <existing temporary folder>` with ffmpeg available and take the four diagnostic signals from the printed directory. The example uses the same short signal repeatedly for each rendition. Play only in a local test harness.

1. In Session publish a mix. The current version moves to previous. A third version displaces the oldest from the link.
2. Choose Share review. Set the song selection, access, versions, password and expiry, then Create link.
3. Switch to Guest. Check password rejection, open a song, compare while playing, and try Match loudness and Lossless. A seek outside the common bar grid uses seconds.
4. Choose Go offline. Add a name and a range comment, reply and reconnect. Switch to Session to resolve a thread.
5. End or expire the grant while audio is playing. The player must stop. A fresh link starts with no guest notes.

The example controls simulate independent roles in a single page. They provide no access control outside the fixture. Production integration requires Drive authorization, pinned compressed and lossless renders, range reads, a revocation heartbeat, and a separate review before deployment.
