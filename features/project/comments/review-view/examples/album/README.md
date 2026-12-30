# Review a mix locally

The album example mounts the shared Session and guest components over an in-memory Drive double. The small top bar belongs to the test fixture. Use invented names and a test password. No link is issued and reloading discards changes.

Build with `cargo build -p review-view --example album --target wasm32-unknown-unknown`. Use the wasm-bindgen CLI matching the workspace lockfile with `--target web` on the example. Mount its module on a page with a `main` element whose ID is `main`. Supply cover.svg and the Session and transparent Studio marks from taste/fasttrackstudio/marks beside that page. Run `bash fixtures.sh <existing temporary folder>` with ffmpeg available and take the four diagnostic signals from the printed directory. The example uses the same short signal repeatedly for each rendition. Play only in a local test harness.

1. In Session publish a mix. The current version moves to previous. A third version displaces the oldest from the link.
2. Choose Share review. Set song selection, comments, versions, lossless, password and end date, then Copy link.
3. Switch to Guest. Check password rejection, open a song, compare while playing, and try Match loudness and Lossless. A seek outside the common bar grid uses seconds.
4. Choose Go offline. Add a name and a range comment, reply and reconnect. Switch to Session to resolve a thread.
5. End or expire the grant while audio is playing. The player must stop. A fresh link starts with no guest notes.

The example controls simulate independent roles on one page. They provide no access control outside the fixture.

## Sending a review

On the home computer, sign in to Drive and Session with the same address. Run the Drive agent connected to the hosted node in the organization that should see the renders. Session reads the agent's settings and needs ffmpeg with libmp3lame on its executable path. Keep the computer and Drive agent online for playback.

On a signed-in phone, join a saved song on that computer, open Listen, choose Send a mix, enter a public title and choose Render and send. The first time, check the organization before approving the Session Reviews folder. Members can access the folder's files, including the lossless render. Guest links from the phone allow listening to the compressed mix and commenting for 30 days. Copy the link from the phone.

From a desktop master WAV render, choose Review this mix for version selection, password, dates, lossless access and ending links. End the current link before sending another from the phone.

## Disposable HTTPS test

The ignored Studio test `send_a_mix_while_the_copy_plays` uses a synthetic song, a separate Drive agent in the fixture space and a local HTTPS proxy. Set `SESSION_REVIEW_PAIR` only for that test. The fixture contains agent/config.json, token, private/ca.pem and an empty home/Renders. Use a local certificate for localhost on port 4799, forward /studio/api unchanged to the fixture's hosted node on port 4798, and serve the guest example under /review/. Keep credentials, the private catalogue and the link outside the web root. Open private/link in a fresh browser, verify playback and posting, then remove the file to let Session revoke the grant. Confirm the next heartbeat closes the page.
