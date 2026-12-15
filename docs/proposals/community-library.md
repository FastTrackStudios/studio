# Proposal: the account library, share links and the community library

Status: **proposal** (2026-12-15). Docs only; no code yet. Each phase below is
a set of small PRs; nothing here is built. The owner's answers to the open
questions (2026-12-15) are folded in; see
[Open questions, answered](#open-questions-answered).

## What the owner asked for

Owner, 2026-12-15, summarised:

- "One of the big advantages of Signal is that we have plug-ins and effects
  that can have different algorithms and different faces. I want this to be
  a community, where people can build, upload and share these things":
  faces, effects and algorithms, Session themes, Signal themes, chart views
  (a chart view is a theme too).
- "There has to be a built-in theme browser inside the main
  fasttrackstudio.app page, not built into Signal or Session itself." One
  central browser for all of it.
- "FastTrackStudio is the management layer that syncs all of this together,
  but we want all of this to be manageable by other software as well, like
  Planning Center, and the main app will be our version of that."
- "My entire rig lives there and can be shared, or I can share just a single
  preset, or a single profile, or a single setlist." Everything is tied to
  the person's account.

And the owner's answers to the open questions (same day):

| question | answer |
|---|---|
| Share by link | Anyone can share a whole rig or a single preset by a link. It opens in fasttrackstudio.app with a preview and Install/Open, and works signed out (view, then sign in to install). **Phase 1.** |
| Moderation | The owner moderates personally when needed. Owner-only takedown and ban tools; no queue, no automated review. |
| Paid content | None. Free only. |
| Responsibility | Authors are responsible for their own content: a terms line they accept when publishing, and a Report button that reaches the owner. |
| At launch | Faces, themes (Session, Signal, chart views), presets and rigs. **No community algorithms.** |
| Custom DSP | Explore how it could work, out of launch scope: JSFX as a candidate beside generic options. See [Community DSP](#community-dsp-not-in-launch-scope). |

## In one paragraph

Every account has **one library** in the cloud: its rigs, profiles, presets,
captures, the faces and themes it uses, its setlists and songs. It lives in
the account's own space on Drive (the architect VPS), signed in with fts-auth,
and syncs offline-first to every device the person signs in on. **Anything in
it, at any size, can be shared by a link**: the link names an immutable
snapshot of that item **and everything it needs** (its dependency closure),
which a receiver previews in fasttrackstudio.app (signed out too) and adds
to their own library **as a copy**, optionally following the original's
updates. The same item can instead be shared with a team, or **published** to
the community library, which is the same packages with a public index,
search, ratings, reports and owner-only takedown. All of it is **data**
(Frame faces, theme packs, Styx presets, JSON profiles, NAM/IR captures):
no native code is ever shared. The API that FastTrackStudio.app uses for all
this, and for setlists, songs, people and teams, is one documented HTTP
API with OAuth scopes and webhooks, so Planning Center (or anything else)
can manage the same data.

## What exists today (read before building)

| piece | where | what it gives this design |
|---|---|---|
| One sign-in | fts-auth (architect's `apps/auth-server`), `account-auth` (`features/session/accounts/account-auth`) | the account and its orgs; no second auth |
| One storage | Drive on the architect VPS; `drive-access` (contract), `web-drive-access`, `drive-access-fake`, `drive-access-conformance` | an org's tree by `DocPath`, writes with a base version (`DriveError::Conflict`), subscriptions, projects, share links (`ShareLink`, `ShareRequest`, `Level`), comments |
| Media | Drive's storage servers (battleship, Starcommand) hold multitracks; the VPS holds reference proxies and session data (S3) | a setlist's media is referenced by hash and fetched on demand |
| The hub | `apps/fasttrackstudio` (thin `main` over `studio-web`'s shell, `App::FastTrackStudio`), `setlist-planner` (`hub-pages`), `setlist-send` | where the browser and share previews live |
| Setlists, songs, people | `setlist` (`SetlistAction`, `Setlists::apply`, `Event`, `Lineup`), `song` (`Song`, `PartChart`, `Library`), `people` (`Person`, `Seat`, `Team`) | the management API's values and actions, already contracts |
| Faces | `plugin-faces` (Frame markup + catalogs), `block-faces` (`choice`: which face a block wears from `rig-faces/faces.json`; `binding`: control ↔ parameter), `face` (`FormFactor`, `Registry`, `GenericFace`), `docs/signal/blocks.md` (14 kinds, 115 algorithms, 113 with a face) | a face is already data: `.frame` documents (with a pure `bind:` expression language) plus a manifest entry and a binding table |
| Session themes | `theme` crate (`daw-theme`: `spec`, `pack`, `source` installs a pack from `owner/repo@rev`, `audit`, `check`, `watch`, `library`, `gallery`), `features/ui/themes/` (`fts` built in; ableton, protools in their own repos) | a theme pack is already a shareable, versioned, checked, hot-reloaded folder |
| Signal and app themes | `launcher-view`'s `theme.rs` (`Palette` per app, `theme::css(App)`), `signal-live-view`'s `tablet/tokens.rs` (values, held to `theme::SIGNAL` by `signal-pages/tests/theme.rs`) | compiled constants today: must become data first (phase 1) |
| Chart views | the engraver's `ChartTheme` (`render` colours, `geometry`, `typography`, `artwork`; `ChartTheme::from_tokens` over `chart.paper`, `chart.ink`, …; `layout_key`) | a chart view is a `ChartTheme` written as data |
| Presets | `signal` (`BlockPreset`, `ModulePreset`, `LayerPreset`, `ChainPreset`, `PresetAction`), `preset-library` (Styx files under `Blocks`, `Modules`, `Layers`, `Chains`; factory read-only) | presets are already one Styx file each, with an id inside |
| Rigs | `signal-performance` (`Profile`: stacks of patches, footswitches; `ProfileEdit`), `signal-performance-store` (profile JSON), factory `apps/signal/factory/` | a rig is a profile plus the presets and captures it names |
| Factory updates | `apps/signal/factory` install: `factory/installed.json` keeps each file's FNV-1a hash; a file is updated only where the home's copy is still what the factory wrote | exactly the rule for "follow the original's updates" |
| User libraries with hot reload | `light-effect-library` (Luau in a sandboxed state: read-only globals, no `require`/files/network, memory limit, interrupt time budget, last good version kept), `effect-library`, `effect-library-folder` | the pattern for any scripted content; lighting stays out of launch scope here |
| Plug-in sandbox | `plugin-sandbox` (a plug-in in its own process; each block posted through atomic shared memory up to a fixed deadline; late = dry, dead = dry) | where any community DSP would run on desktop |
| Commands and MCP | `actions::CATALOG`, `action-surface` (every action an op with a schema and effect), `studio-mcp`, `docs/mcp/devices.md` | every library operation is an action, reachable from UI, CLI, MCP and the HTTP API by one name |

What this design does **not** add: a second sign-in, a second storage, a
second share-link scheme, a second preset format or a second theme format.

## 1. What can be shared: the package

### One package format for every kind

A **package** is a folder (or its `.ftspkg` archive) with a manifest, the
files of one item, and a content index:

```text
package.styx            the manifest (below)
content.index           sha256 of every file, sorted by path
content.index.minisig   the library's signature over the index (and the author's, optional)
files/…                 the item's files, as each kind keeps them today
preview/…               pictures made by the library service, never by the author
```

The archive and verification are architect's `architect-extension-archive`
scheme (a content index of SHA-256s signed with minisign, refused unsigned
or tampered whichever way it arrived). Studio pins a lean architect today
(`8067eba`); until it pins a tag carrying that crate, `library-package` holds
the same scheme in a few dozen lines, and switches when it can.

```text
// package.styx
format 1
id "pkg_01JF…"                       // the library's id, stable across versions
kind face                            // face | session-theme | signal-theme | chart-view
                                     // | block-preset | module-preset | layer-preset | chain-preset
                                     // | profile | rig | capture | setlist | song
name "Vintage Plate"
version "1.2.0"                      // semver; a published version is never changed
author { account "acct_…", name "…" } // from the fts-auth token at upload, never typed
licence "CC-BY-4.0"                  // SPDX; to publish: the default or one from the short list; any to share privately
terms-accepted "2026-12-15"          // the date the author accepted the publishing terms
requires {                           // compatibility ranges against what the app provides
  face-spec "^2"                     // Frame face markup + bind: expressions
  signal-blocks "^1"                 // the block contracts (kinds, parameter ids)
}
depends {                            // other packages, by id and range, resolved at share time
  "pkg_01JE…" "^1"                   // e.g. the plate face this preset's block wears
}
provides {                           // what it adds, so the app knows where it goes
  face { id "82-verb-plate-vintage", for { kind reverb, algorithm "Plate" }, rooms [row desktop ipad phone] }
}
```

### The kinds

| kind | files | checked by (before upload and again on install) | goes to |
|---|---|---|---|
| `face` | `.frame` documents per room (row, desktop, iPad, phone, amp proportions) + one `faces.json`-shaped entry + its binding table | Frame compiles every document; every `bind:` names a control the binding maps; every bound parameter id exists in the block kind's contract for the `signal-blocks` range; sizes fit their `FormFactor` (`face-form`) | `block-faces` `choice` (as another manifest entry), `face` `Registry` |
| `session-theme` | a `daw-theme` pack (`pack.styx`, `themes/…`) | `daw-theme check` (spec) and `daw-theme audit` (complete, readable, track colours apart, meters in order) | the themes directory, picked with `workspace.set_theme` |
| `signal-theme` | a palette file (the `Palette` fields of `launcher-view`'s `theme.rs` and `tokens.rs`'s roles, written as data) | the contrast rules `theme.rs`'s tests hold today (text ≥ 4.5:1 on every surface, accent ink, focus ring ≥ 3:1) | Signal's palette, live |
| `chart-view` | a `ChartTheme` as data: tokens (`chart.paper`, `chart.ink`, `chart.staff`, `chart.repeat`, `chart.marker`, …), `geometry`, `typography`, `artwork` as SVG path data | tokens parse; ink on paper ≥ 4.5:1; artwork paths bounded in count and size | every chart view (`ChartView::set_theme`), in Session, Signal's chart pane and FastTrackStudio |
| `block-preset` … `chain-preset` | one `preset-library` Styx file | `signal` parses it; every parameter id exists for its block kind | the account's `Presets/…` |
| `profile` | one `signal-performance` profile | `Profile` loads; every preset and capture it names is in `depends` | `Profiles/` |
| `rig` | a profile + its stacks, patches (the owner's "scenes"), presets, captures and the faces and theme it was set up with, as dependencies | the closure is complete (below) | the whole of the above |
| `capture` | a NAM model or a cab IR, plus its source line | it loads as NAM / as a WAV IR, under a size cap | `Captures/` |
| `setlist` | a `setlist` file, its songs, their arrangements and charts; media **by reference only** (below) | `Setlists::apply` accepts it; every song it names is in the package or a dependency | `Setlists/`, `Songs/` |
| `song` | a `song` folder's documents (song file, charts, part charts, the session's structure), media by reference | `song` loads | `Songs/` |

Lighting effects (Luau) and Ignition shows are **not** kinds at launch (the
owner's launch list). They are data with a sandbox already
(`light-effect-library`), so they can be added later as two more rows.
Ignition's busk page keeps its Console look; it gets no community theme.

### What can never be shared

- **Native code of any kind.** No shared library, no executable, no plug-in
  binary (CLAP/VST3/AU), no Rust, no `build.rs`, no generated C++. A package
  with a file the kind doesn't list is refused at upload and at install.
- **Third-party captures we may not redistribute.** The factory captures live
  in the private `signal-factory-captures` repo; a rig that uses one names it
  by its factory path (`{captures}/<amp>/<file>`) and the receiver's own
  factory supplies it. A rig is never a way to republish them. A person's
  own NAM captures and IRs are not these: they may be published publicly in
  the community library.
- **Multitrack media inside a package.** A setlist or song shares references
  (hashes); the bytes stay on Drive's storage servers and reach a receiver
  only through a grant the sharer gives (see "A setlist's media").

### What is scripted, and how it stays sandboxed

At launch, nothing shared runs code. The two expression languages in the
launch kinds are **pure and bounded**:

- Frame's `bind:` expressions (arithmetic, `alpha()`, `fmt()`, conditionals
  over named values) evaluate with no I/O, no loops and no state. The face
  check rejects a document over a node count and an expression over a length.
- Theme tokens and chart tokens are values, not expressions.

When scripted kinds come (lighting effects; later, community DSP), each runs
in the sandbox its runtime already has or the Community DSP section below picks:
`light-effect-library`'s per-file Luau state (read-only globals, no
`require`, `load`, files, network or processes, memory limit, interrupt-time
budget, last good version kept), and for DSP the `plugin-sandbox` process.

## 2. The account library

### Where it lives

The account's library is a folder tree in the account's **own space on
Drive** (the person's personal org at fts-auth; a team's library is the same
tree in the team's org):

```text
Library/
  Rigs/<name>/            rig.styx (the profile + the closure's ids)
  Profiles/<name>.json
  Presets/Blocks|Modules|Layers|Chains/<name>.styx      (preset-library's layout, unchanged)
  Captures/<amp or cab>/<file>
  Faces/<package id>/…    installed face packages
  Themes/Session|Signal|Charts/<package id>/…
  Setlists/<name>.setlist
  Songs/<song>/…          (song's layout, unchanged; media by hash)
  .library/
    origins.styx          for each copied item: its package id, version, file hashes as installed
    in-use.styx           which face, theme and chart view this account has picked per app
```

`studio-config` already names the presets, songs and setlists folders; on a
signed-in device they point into this tree's local replica.

### Sync: offline-first on every device

- Each device keeps a full local replica of `Library/` (on the web: the
  browser's storage; media excepted). Reads and edits work with no network.
- Edits are written locally and pushed through Drive's `/sync` with a base
  version (`DriveAccess::write(…, base)`). A preset, profile or theme file is
  whole-file data, so a write over a different base is a **conflict**
  (`DriveError::Conflict`): the later write is kept as `<name> (from <device>)`
  beside the other, never lost, and the app shows both. Setlists keep their
  existing rules (they are not CRDT documents: `setlist`'s module doc).
- A device signing in pulls the tree; a device signing out keeps nothing of
  that account's library.
- Hot reload: the apps already watch theme packs (`daw-theme` `watch`) and
  the lighting library (`effect-library-folder` `poll`). The library watcher
  extends that to `Library/`: a face, theme or chart view changed on another
  device redraws this one, and a broken file keeps the last good one on
  screen with the reason on the window's line (the theme rule today).

### Ownership and permissions

```text
 account (fts-auth)                 team (an fts-auth org)
   └─ owns its Library/               └─ owns its Library/ (members by role)
        └─ items (files)                    └─ items
              │
              ├─ share: private link  ── anyone holding the link: view; sign in → add a copy
              ├─ share: team          ── members of that team: view and add; editors: edit the team's copy
              └─ publish              ── everyone: listed in the community library
```

| who | on an item in my library | on a team's item | on a link's snapshot | on a published package |
|---|---|---|---|---|
| me (owner) | read, edit, delete, share, publish, revoke | as my team role allows | revoke, re-snapshot | publish versions, unlist |
| a team member | — | viewer: read, add a copy; editor: edit; admin: share, publish for the team | — | — |
| anyone with the link (signed out) | — | — | view the preview | view, preview |
| anyone signed in with the link | — | — | add a copy to my library | add a copy, rate, report |
| the owner (moderator role) | — | — | take down | take down, restore, ban the author |

Rules:

- **Every item has one owner**: an account or a team. A copy is a new item
  owned by whoever added it.
- **A share is of a snapshot, not of the live file.** Sharing freezes the
  item and its closure as a package version; editing my original later
  doesn't change what the link shows until I re-snapshot (one press: "Update
  the link").
- **Revoking** a link makes it 404 on the next request; copies already
  added stay their holders' (they are copies).
- The checks are the server's (Drive's), never the client's: a client is
  told what it may do, it doesn't decide.

## 3. Share links

### Any item, any size

| shared | the snapshot holds | the receiver gets |
|---|---|---|
| one block preset | the preset + the face its block wears, if not the factory's | the preset in `Presets/Blocks` |
| one profile | the profile + every preset, capture and face it names | the profile and its closure |
| a whole rig | a profile, its stacks and patches, presets, captures, the faces and the Signal theme it was set up with | all of it, under `Rigs/<name>` |
| one face / theme / chart view | the package | it installed, and offered "Use it now" |
| one setlist | the setlist, each song's documents, arrangements, master rhythm and part charts | the setlist and its songs; media by reference (below) |

### How a link resolves its dependencies

At share time the library service computes the **closure**:

1. Start from the item; read the references its kind declares (a profile's
   preset ids and capture paths; a preset's block kind and algorithm → the
   face `choice` would pick; a rig's theme; a setlist's song ids → each song's
   chart files and arrangement paths).
2. For each reference: **factory** content (the app ships it: the factory
   presets, factory captures, built-in faces and the `fts` theme) is named
   by factory id and version, not copied; an item in the sharer's library
   is snapshotted as a package (once per content hash); a package already
   in the library (installed from someone else) is named by its id and
   version.
3. The snapshot is the root package with a `depends` list pinning exact
   versions. It is immutable from then on.

On add, the receiver's app installs the closure in dependency order, skipping
any package whose content hash it already has, and reports what it couldn't
supply (a factory capture the receiver's app version doesn't have: the block
stays and passes its sound with the reason shown, the rule `effect-making`'s
`Unmade` applies today).

### The link and the preview

A link is Drive's existing share link (`ShareLink`: an org and a token,
opened at `/s/<org>/<token>` on fasttrackstudio.app), extended with an
**item** level beside the project levels it has (`Level`), so there is one
scheme. It opens in **fasttrackstudio.app** (`apps/fasttrackstudio`), never
in Signal or Session, and works **signed out**:

- **Preview, signed out:** the item's name, author, licence, version, what it
  contains (the closure as a list), and pictures the service made: a face in
  each of its rooms, a theme's gallery shots (`daw-theme`'s `gallery`), a chart
  view over a sample chart, a preset's parameter values on its face, a rig's
  stacks and patches, a setlist's songs, keys and reference player.
- **Add to my library:** sign in (fts-auth, then back to the same link),
  then the closure is copied into the account's `Library/`.
- **Open in Signal / Session:** after adding, the same `Open in…` the hub
  already has (`https://<app>.fasttrackstudio.app/…`), or the desktop app by
  its link scheme when installed.

### A setlist's media

A setlist link never puts media inside the package. The snapshot lists each
song's reference audio and multitracks by hash and storage location, and the
link carries a **read grant** on exactly those hashes at a level the sharer
picks:

- **Reference audio only (the default).** A shared setlist opens with the
  reference audio only. The receiver plays the reference proxy from the VPS
  at once.
- **Full multitracks (the sharer's grant).** The sharer can grant the full
  multitracks. The receiver can then play them, fetched on demand from the
  storage servers through Drive as Session does today, and **download
  everything** ("Keep the audio"), which counts against the receiver's
  storage.

There is **no copy protection**: a grant of the multitracks is a grant of the
files, and nothing here is streaming-only, watermarked or time-limited.
Revoking the link stops further fetches; files already downloaded stay their
holder's. "Add to my library" copies the setlist and songs' documents and
keeps the media references; the receiver's copy keeps working while the
grant does, or from the downloaded files.

### Copy, then follow updates or not

Adding always makes a **copy**: the receiver's own item, editable at once.
The copy remembers where it came from in `.library/origins.styx` (package id,
version, each file's hash as installed). The receiver chooses one of:

- **Keep as mine** (default): no updates are offered.
- **Follow updates**: when the origin publishes a new version (a
  re-snapshotted link, a team's update, a published version), the app offers
  it. Accepting updates **only files still exactly as installed**: the
  factory library's rule (`apps/signal/factory`, `installed.json`). A file
  the receiver edited is never overwritten; the new version's file is put
  beside it (`<name> (update 1.3.0)`) and the item is marked "diverged".
  Updates are offered, never applied silently, and never mid-song.

A **team's copy** is different: it **follows its original automatically**, so
members are always on the team's latest. Every version the team's copy has
had is kept as a full **version history**, and any version can be restored
(a restore is an edit, so an editor or admin does it). Because nothing is
lost, a team's copy does not use the untouched-files rule: a new version
arrives as a new entry in the history. A person's copy is still only offered
updates, as above.

## 4. Team sharing and publishing

The same snapshot can be shared three ways, and changed between them:

- **Private by link:** the default; above.
- **With a team:** the package is listed in the team's `Library/` view in
  FastTrackStudio and its members get it at their role (`setlist-send`'s
  per-person links stay for sending a set; team sharing is for library items).
  The team's copy follows its original automatically and keeps a full
  version history (see "Copy, then follow updates or not").
- **Published:** the package version is listed in the community library.
  Publishing asks for a licence (SPDX) and the **terms line**:

  > I made this or have the right to share it, I'm responsible for it, and
  > I'm sharing it free for anyone to use under the licence I picked.

  Accepting it is recorded in the manifest (`terms-accepted`) and on the
  account. Free only: there is no price field, no paid tier, no payout.

## 5. The library service on the VPS

### Where it runs

The server side is a service of **Drive** on the architect VPS (the same
node that serves `/studio/api` and share links), so storage, the account's
space and share links stay one system. Package bytes are content-addressed
blobs in Drive's bucket (R2, `architect`); the community index is a table
in Drive. Studio holds the contract and the clients, as it does for
`drive-access`.

### The contract

New crates in Studio, made with `just new`:

| crate | kind | holds |
|---|---|---|
| `library-package` | contract | `Manifest`, `Kind`, `PackageId`, `Version`, `Requires`, `Depends`, `Closure`, `Licence`; the check rules as pure functions; `PackageError` |
| `library-package-check` | library | the per-kind checks (Frame compile, `daw-theme` check/audit, contrast, preset parse, closure completeness) |
| `account-library` | contract | `AccountLibrary` service; `LibraryItem`, `ItemRef`, `Origin`, `FollowMode`, `ShareTarget { Link, Team, Public }`; `LibraryAction` + `apply` |
| `community-library` | contract | `CommunityLibrary` service; `Listing`, `Query`, `Rating`, `Report`, `Moderation` |
| `library-web` | implementation | both services over Drive's HTTP API (on `web-drive-access`'s connection) |
| `library-fake` | implementation | both in memory; the harness and every consumer's tests |
| `library-conformance` | library | what every implementation promises, run by the web one against a dev Drive and by the fake |
| `library-pull` | implementation | install a closure into the local replica, `origins.styx`, follow-updates, hot reload notices |
| `library-browser` | ui | the central browser and the share preview pages, in `hub-pages` |

`AccountLibrary` (each method an action in `actions::CATALOG`, so the UI,
CLI, MCP and the HTTP API run the same thing):

| action | effect | does |
|---|---|---|
| `library.list` | reads | items in my library (or a team's), by kind |
| `library.share` | changes | snapshot an item and its closure; make a link, a team share or both |
| `library.update_share` | changes | re-snapshot a link to the item as it is now |
| `library.revoke_share` | destroys | the link 404s from the next request |
| `library.open_share` | reads | a link's preview (signed out allowed) |
| `library.add` | changes | copy a link's or listing's closure into my library; `follow: bool` |
| `library.updates` | reads | updates offered to items I follow |
| `library.accept_update` | changes | apply one, under the untouched-files rule |
| `library.use` | changes | pick a face, theme or chart view for an app on this account |

`CommunityLibrary`:

| action | effect | does |
|---|---|---|
| `community.publish` | changes | list a version publicly (licence and terms required) |
| `community.unlist` | changes | the author hides a package from search; existing copies stay |
| `community.search` | reads | by kind, text, tags (`sound-tags` for presets and captures), block kind, algorithm, app, sort (new, rating, installs) |
| `community.get` | reads | one listing with its versions and previews |
| `community.rate` | changes | one 1–5 rating per account per package |
| `community.report` | changes | a reason and a note; reaches the owner |
| `community.take_down` | destroys | moderator only (below) |
| `community.restore` | changes | moderator only |
| `community.ban` | destroys | moderator only: an account can no longer publish or share publicly; its public packages are taken down |
| `community.unban` | changes | moderator only |

### Publish and version

- Upload: the client packs, the server **re-runs every check**
  (`library-package-check` compiled into the server), makes the previews
  itself (Frame renders faces headless; `daw-theme` `gallery`; the engraver
  draws chart views), records the author from the fts-auth token, signs the
  content index with the library's key, and stores the blobs.
- A version is immutable. A new version must be a higher semver; a version
  can be unlisted, never edited.
- Install verifies the signature against the library's public key built
  into the apps, then the content index, then runs the kind's check again
  on the device before anything is used.

### Moderation (the owner, by hand)

No queue, no automated review. The owner's account has a `library-moderator`
role at fts-auth; the moderation actions above are refused for anyone else.
The owner moderates alone: no one else holds the role.

- **Report** (a button on every listing and share preview): the reason
  (broken, offensive, not theirs to share, other) and a note. It reaches the
  owner as an item in their Task inbox (no email) and a row on the moderation
  page in FastTrackStudio (only the moderator sees it). Reports are not shown
  publicly and change nothing on their own.
- **Take down**: the package's listing and every share link to it answer
  "taken down"; installed copies are left alone (they are their holders'
  files), and following them stops offering updates. Reversible (`restore`).
- **Ban**: the account can't publish or make public links; its public
  packages are taken down. Private links between people it already shared
  with keep working unless taken down one by one. Reversible (`unban`).
- Every moderation action is logged with who, when and why, in Drive.

### Licences

Publishing requires a licence, and there is **one default for everything
published: `CC-BY-4.0`**. The publish form pre-selects it for every kind
(faces, themes, chart views, presets, captures and IRs). An author may pick
another from a short list: `CC-BY-SA-4.0`, `CC-BY-NC-4.0` or `CC0-1.0`.

Why one licence suits all of them: every kind is a creative or measured
work, not software. A face is a design, a theme is colours and shapes, a
preset is a set of parameter values, a capture or IR is a measurement of a
real amp or room. CC-BY-4.0 is written for that sort of work, and it covers
database rights too, which measured data can carry. It lets anyone use,
adapt and combine the work in their own rigs, shows and recordings,
commercially too, and asks only for credit, which the manifest's `author`
and the copy's `origins.styx` already keep. It also matches the terms line
(free for anyone to use).

A private link needs no licence (the sharer and receiver are people who know
each other). The licence is shown on every preview and kept in the copy's
`origins.styx`.

## 6. The central browser in fasttrackstudio.app

One browser, in FastTrackStudio only (`library-browser`, mounted in
`hub-pages`). Signal, Session and Ignition have **no browser**; each has a
"Get more…" row that opens fasttrackstudio.app's browser filtered to its kind
(Signal's face picker opens it on `kind=face&block=reverb&algorithm=Plate`).

| page | shows |
|---|---|
| **Browse** | tabs: Faces · Session themes · Signal themes · Chart views · Presets · Captures · Rigs; search, tags, sort; cards with a rendered preview |
| **A listing** | the previews (every room of a face, a theme's gallery, a chart view over a sample chart), author, licence, versions with notes, rating, installs, what it needs, Report; **Add to my library** / **Add to team…** and, once added, **Use it** |
| **My library** | everything I own, by kind; each with Share (link / team / publish), its links and who opened them, Follow state, updates offered |
| **A team's library** | the same for a team I'm in, at my role |
| **A share link** (`/s/<org>/<token>`) | the preview above, signed out allowed, with Add / Open |
| **Moderation** (the owner only) | reports, take downs, bans, the log |

### How Signal, Session and Ignition apply what was picked

1. The browser writes the choice: `library.add` copies the package into
   `Library/`, `library.use` records the pick in `.library/in-use.styx`.
2. Each signed-in device's replica receives both through Drive's sync.
3. Each app's library watcher sees the change and applies it **live**:
   - a face: added to `block-faces`' choices and the `face` registry; the FX row
     redraws the blocks it applies to;
   - a Session theme: the themes directory gets the pack; the window switches
     to it as `workspace.set_theme` does today;
   - a Signal theme: the palette is replaced; the screen redraws;
   - a chart view: `ChartTheme` swapped (a repaint, or a background re-layout
     when its `layout_key` changed);
   - presets, profiles, rigs, setlists: appear in the app's lists.
4. **Offline-first:** an app with no network uses what its replica has;
   nothing is ever fetched while a song plays, and a theme or face swap never
   happens mid-song unless the person pressed it on that device.
5. A package that fails its on-device check is not applied; the app keeps
   what it had and says why.

## 7. The open management API

### One API, ours first

FastTrackStudio.app reads and writes the org's data today through
`studio-web`'s library over Drive files. This proposal makes the **actions**
the API: every contract's action (`SetlistAction`, `LibraryAction`, the
people and song actions, the library services above) is already one value
with one `apply`, named in `actions::CATALOG` with its schema and effect
(`action-surface`). The HTTP API is that table, served by Drive's node for an
org, plus read resources:

```text
GET  /api/v1/orgs/{org}/setlists[/{id}]          setlist::Setlist
GET  /api/v1/orgs/{org}/events[/{id}]            setlist::Event
GET  /api/v1/orgs/{org}/songs[/{id}]             song::Song (+ arrangements, charts)
GET  /api/v1/orgs/{org}/people[/{id}]            people::Person
GET  /api/v1/orgs/{org}/teams[/{id}]             people::Team
GET  /api/v1/orgs/{org}/rigs | profiles | presets
GET  /api/v1/orgs/{org}/themes                   installed and in use per app
GET  /api/v1/library/…                           community.search / get
POST /api/v1/orgs/{org}/actions                  {"action": "setlist.add_entry", …} → the answer or the refusal
GET  /api/v1/actions                             the table: names, schemas, effects
POST /api/v1/webhooks | DELETE /api/v1/webhooks/{id}
```

- **One door for writes:** `POST …/actions` takes the same JSON the MCP takes
  and runs it through the same `execute`; a refusal is the contract's error
  (`{"contract": "setlist", "error": …}`), as `action-surface` writes it.
- **FastTrackStudio.app uses exactly this API.** Its pages call it through a
  typed client generated from the table; there is no private endpoint.
- **Documented:** an OpenAPI file generated from the table and the read
  types (schemars is already a contract-allowed dependency), published at
  `/api/v1/openapi.json` with a docs page on fasttrackstudio.app.

### OAuth and scopes

Third-party apps are fts-auth OAuth clients (authorization code + PKCE; a
server-side integration may use a client secret). A token carries the org
and scopes:

| scope | allows |
|---|---|
| `setlists:read` / `setlists:write` | setlists, events, lineups |
| `songs:read` / `songs:write` | songs, arrangements, charts, keys |
| `people:read` / `people:write` | people, seats, teams |
| `rigs:read` / `rigs:write` | profiles, presets, rigs |
| `library:read` / `library:write` | the account library, shares (not publishing) |
| `library:publish` | publish and unlist (never granted to third parties by default) |
| `media:read` | reference audio and multitrack grants |
| `webhooks` | manage webhooks |

An action's effect bounds it: a `destroys` action needs the `:write` scope
**and** the person's confirmation on first use by that client.

### Webhooks

Signed (HMAC-SHA256 over the body with the webhook's secret, `X-FTS-Signature`),
retried with backoff for 24 hours, at-least-once with an event id to dedupe:

`setlist.created|changed|deleted`, `event.*`, `song.*`, `person.*`,
`team.*`, `lineup.changed`, `library.item_shared`, `library.update_published`.
The payload carries the id, the new version's content hash and the action
that made it (so a sync partner can skip its own echoes).

### Planning Center mapping

Planning Center Services is the main target (churches and bands already plan
there), and the only product the connector covers at first. The connector is an integration on the VPS that holds a Planning
Center OAuth connection per org and speaks our API and theirs.

| Planning Center | FastTrackStudio | notes |
|---|---|---|
| Service type | an `Event` series (recurring event) | |
| Plan (date, times, title, series) | `Event` occurrence + its `Setlist` (`Details`: date, times, venue, notes) | one plan → one event with one setlist |
| Plan item (song) | setlist `Entry` (song) | order kept; headers → section entries; non-song items → non-song entries |
| Plan item's arrangement | `Entry`'s arrangement | by name; created in the song if missing |
| Plan item's key | `Entry`'s key (`SetEntryKey`) | Planning Center's key name parsed to our key |
| Song (title, author, CCLI) | `song::Song` (title, writers, CCLI number) | matched by CCLI number first, then title |
| Arrangement (name, BPM, meter, length, chord chart text) | an arrangement of the song (tempo, meter); chord chart imported to a Keyflow master rhythm chart draft | chart import is one-way and creates a draft; never overwrites a chart edited here |
| Key (arrangement keys) | the song's keys | |
| Person | `people::Person` | matched by email |
| Team, position | `people::Team`, `Seat` | positions mapped once to seats by the org (a table the connector keeps) |
| Plan person (scheduled, status) | `Lineup` position holder | accepted → on the lineup; declined → off |

**Sync direction and conflicts**, field by field (the owner of a field wins):

| field | owned by | direction |
|---|---|---|
| plan dates, times, title, people scheduled and their status | Planning Center | PC → FTS |
| song order, keys, arrangements chosen for the plan | either | both ways, last write wins by timestamp; a write on both sides within one sync interval keeps Planning Center's and records ours as a note on the entry ("changed here too: key G") |
| song metadata (title, CCLI, writers) | Planning Center when linked | PC → FTS |
| charts, sessions, rigs, lighting, references, part charts | FastTrackStudio | never sent to PC (links to them are, as a plan note, if the org turns it on) |
| people's seats | FastTrackStudio, seeded from PC positions | PC → FTS on first link only |

- Each record keeps its Planning Center id and the last version seen on each
  side; an echo of our own write (by the action id in our webhook, by the
  version on theirs) is skipped.
- Planning Center changes arrive by their webhooks where available, else
  by polling the plans in a window (the next 8 weeks and the last 1).
- Unlinking keeps everything in FastTrackStudio as plain data.

Other managers (a school's roster system, another planner) use the same API
with no connector: OAuth, the actions door and webhooks.

## 8. Phasing

Each numbered step is one small PR (or two) that merges on its own; a later
step needs only the ones before it in its phase.

**Phase 1: the account library and share by link** (the owner's first slice)

1. `library-package` contract: manifest, kinds (presets, profile, rig, face,
   session theme, setlist, song), versions, closure, errors; tests with plain
   values.
2. `library-package-check`: the preset, profile and rig checks first; then
   face (Frame compile + binding against `signal-blocks`); then `daw-theme`.
3. Signal's palette as data: `launcher-view`'s `theme.rs` `Palette` and
   `tokens.rs` read from one palette file, the contrast tests kept; the
   `signal-theme` kind. Chart views as data: `ChartTheme` read from a file
   through `from_tokens` plus geometry and typography; the `chart-view` kind.
4. `account-library` contract + `library-fake` + `library-conformance`.
5. The account's `Library/` tree on Drive and the local replica: the apps'
   preset, profile, song and setlist folders point into it when signed in;
   conflict copies; the watcher.
6. Drive: item-level share links (`Level::Item`), snapshot + closure, the
   signed-out preview endpoint, previews rendered on the server.
7. `library-web` over Drive; `library.share`, `library.open_share`,
   `library.add`, `library.revoke_share`.
8. FastTrackStudio: the share link page (signed out preview → sign in → Add
   → Open in…), and "Share…" on any item in My library.
9. Signal and Session: "Share…" on a rig, profile, preset and setlist, which
   calls `library.share` and copies the link.
10. Follow updates: `origins.styx`, `library.updates`, `library.accept_update`
    with the untouched-files rule; team copies follow automatically, with a
    full version history and restore.
11. Setlist media grants: reference-only (the default) and
    reference-and-multitracks links, the latter downloadable by the receiver.

**Phase 2: the community library**

12. `community-library` contract, fake, conformance; the terms line and
    licence on publish.
13. Drive: the index, search, ratings, reports to the owner, the moderator
    role and its actions, the log.
14. `library-browser`: Browse, a listing, My library, a team's library.
15. "Get more…" rows in Signal, Session (faces, themes, chart views).
16. The moderation page.

**Phase 3: the open API**

17. `/api/v1` read resources and the actions door on Drive's node, from the
    catalog; OpenAPI generated; FastTrackStudio.app moved onto it.
18. fts-auth: third-party OAuth clients and the scopes.
19. Webhooks.

**Phase 4: Planning Center**

20. The connector: OAuth to Planning Center, the mapping table, a first
    import of service types, plans, songs, people and teams.
21. Two-way sync of song order, keys and arrangements with the conflict rule;
    webhooks both ways.

**Later:** lighting effects and Ignition shows as kinds; community DSP (below).

## Community DSP (not in launch scope)

Community-written DSP does not ship at launch: the launch library has no
algorithms. The owner's rule is that **every DSP must run on iOS and the
web**, so a way that needs a JIT or downloaded native code there is out. The
decision: the block graph first, then JSFX (and similar EEL2-style scripts),
running without a JIT on iOS and the web. This section compares four ways
against what Signal needs.

### What any option must meet

- **Real-time safety:** no allocation, no locks, no waiting, no logging in
  the audio callback; every block finished by its deadline. Studio already
  proves this for its own processors (`rt::assert_no_alloc`, the style
  guide's processor rules).
- **Isolation:** community code must not be able to crash, hang or read
  anything outside its block. Desktop already has the process for this:
  `plugin-sandbox` (one plug-in per child process, blocks through atomic
  shared memory, a fixed deadline; late passes dry, dead passes dry).
- **CPU limits:** a block's budget per audio block, measured; over it, the
  block is bypassed and flagged, never allowed to drag the show.
- **Portability, everywhere:** desktop (macOS, Linux, Windows), iPad/iPhone
  (no JIT: an App Store app can't map memory writable and executable, and
  may not run downloaded native code) and the web (wasm in an AudioWorklet).
  A way that can't run on all of them is not an option.
- **A Signal block with a face:** parameters a block contract can name, so a
  face (`block-faces` binding) or the `face` crate's `GenericFace` can draw it.

### The candidates

#### A. A node graph of Signal's own blocks (data, not code)

A community "effect" is a `chain-preset`-like graph: Signal's compiled blocks
(filters, delays, gains, LFOs via `macro-modulation`, mixers) wired together,
with a few exposed macros as its parameters.

- **Real-time:** as safe as Signal itself; nothing new runs.
- **Process model:** in process; no sandbox needed.
- **CPU:** the sum of known blocks; measurable before install.
- **Portability:** everywhere Signal runs, today.
- **What people can build:** multi-effects, parallel chains, modulated
  filters, tremolo/auto-pan, simple dynamics combinations. Not a new
  algorithm (a new reverb tail, a new saturation curve).
- **Licence:** ours.
- **Effort:** small: it is presets plus exposed macros; a face binds to the
  macros.

```text
// tremolo as a graph (shape only, not a final syntax)
graph "Tremolo" {
  block lfo  { kind {signal "lfo"},  shape sine, rate {sync "1/8"} }
  block gain { kind {signal "gain"} }
  route in -> gain -> out
  modulate lfo -> gain.level { depth macro.depth, centre 1 - macro.depth / 2 }
  macro depth { default 0.5, min 0, max 1 }
  macro rate  { binds lfo.rate, default "1/8" }
}
```

#### B. JSFX (REAPER's JS effects, and similar EEL2-style scripts)

Other effects written in EEL2 (the language JSFX is built on) run on the same
host; "JSFX" below means all of them.

**Can we run it ourselves?** Yes, without REAPER:

- **ysfx**: a JSFX hosting library (compiler and runtime) and plug-in;
  **Apache-2.0** (`jpcima/ysfx`, unmaintained since 2024; the maintained
  fork is `JoepVanlier/ysfx`, Apache-2.0, active in 2026, "modifications to
  support newer JSFX features"). Its README notes Cockos has since released
  JSFX itself as open source under the **LGPL**; ysfx stays its own
  implementation over WDL.
- **EEL2** (in Cockos' WDL): the NS-EEL licence, zlib-style (use, alter and
  redistribute, commercially too, keep the notice).
- REAPER's own stock JS effects carry Cockos' notice and are LGPL; community
  JSFX have whatever licence their authors gave (many GPL, some none).

**Real-time:** a JSFX has a fixed memory model: a flat array of slots
(`ram`) sized at load, plus locals; `@sample`/`@block` code allocates nothing
and calls only built-ins. Loops are bounded only by the author, so a runaway
`while` is possible: the deadline must be enforced outside the code.

**Compilation and sandboxing:** EEL2 compiles to native machine code at load
(x86-64 and AArch64 back ends in `WDL/eel2`), which means generating
executable code from text a stranger wrote, through a compiler that was never
designed as a security boundary. So:

- **Desktop:** run each JSFX in the `plugin-sandbox` child (a JSFX host is
  "a plug-in of any format", `Format::Js` already exists in `plugin-host`).
  A crash or hang costs that block, dry; the child gets no file system or
  network (the JSFX file functions `file_open` etc. answered only from the
  package's own data files).
- **iPad/iPhone: no JIT, committed.** EEL2 has a **portable target**
  (`glue_port.h`: `EEL_TARGET_PORTABLE`, a bytecode it interprets, `EEL_BC_*`
  ops) that generates no machine code, so it passes the platform rule. On
  iOS a JSFX runs on that portable bytecode interpreter, or compiled to wasm
  and run by a wasm interpreter (Wasmtime's Pulley, which architect already
  uses on iOS); never through the JIT. It is slower than the JIT; how much
  slower decides go or no-go in the measurement step below. iOS has no child
  processes for us either, so on iPad it runs in process with an
  instruction-count budget per block (over it: bypassed and flagged).
- **Web: no JIT, committed.** ysfx + EEL2 portable built to wasm, run in the
  AudioWorklet; the same interpreter, the browser's sandbox around it.

**As a Signal block with a face:** a JSFX declares its parameters as
`slider1:…` lines (name, default, range, step, enum labels). Each becomes a
block parameter (`slider1` … `slider256` → parameter ids); the `face`
crate's `GenericFace` draws it at once, and a community face can bind to it
like any block. `@gfx` drawing is ignored at first (our faces replace it).

**Would community JSFX import just work?** Many would: an effect that uses
only `@init`/`@slider`/`@block`/`@sample` and the math built-ins. Not
straight away: effects that draw with `@gfx` (they'd run, with our face
instead of theirs), MIDI effects (`midirecv`/`midisend` need Signal's MIDI
path in and out of the block), effects that `import` libraries or read data
files (need those files in the package), and newer JSFX features ysfx
doesn't have (its README lists differences).

**The Coco mix** (`docs/session/coco-gap-list.md`) has 12 JS instances of
three Cockos effects: `midi/drumtrigger` ×8 (audio → MIDI into RS5K),
`delay/time_adjustment` ×2, `utility/volume_pan_sample_accurate_auto` ×2.
Their names import since #1256; none plays. A JSFX host would play the two
utility ones as written; `drumtrigger` also needs MIDI out of the block into
the sampler. (The gap list's plan maps them to `fts:drum-trigger`, `fts:delay`
and a gain/pan block, which stays the better long-term answer for those three.)

**Effort, in order.** The first step is a measurement, before any host is
built:

1. **Measure on an iPad (early, go or no-go).** Run EEL2's portable
   interpreter, and in the same harness the wasm route, over a test set of
   about ten effects: the Coco mix's three Cockos effects plus typical
   community ones (an EQ, a compressor, a delay, a reverb, a saturator, a
   chorus, a heavy one). For each, record the CPU cost per audio block
   (48 kHz, 128 frames) on the slowest iPad we support, and the same
   effect's cost on the desktop JIT. **Threshold (proposed):** go if, on
   the iPad, the median effect uses at most 5% of the block deadline, none
   uses more than 20%, and the median is within 10× of the desktop JIT's
   cost for the same effect. Either route passing is a go. If neither passes
   it is a **no-go**: JSFX is not built, because a DSP that can't run on iOS
   is not allowed, and the community stays on the graph (A) until another
   way is measured. One small PR.
2. **Desktop host.** A `jsfx-host` implementation crate wrapping ysfx (C/C++
   via `cc`, the maintained fork pinned by commit, vendored under `vendor/`);
   a processor that runs one JSFX per block with sliders as parameters;
   registered as `Format::Js` in the sandbox child; the Coco utility effects
   playing. Roughly six small PRs.
3. **iPad and web.** The route step 1 chose, built into the iOS app and the
   web build, with the per-block budget. A second slice of about the same
   size.

```text
desc: Tremolo (note-synced; an example)
slider1:div=2<0,4,1{1/1,1/2,1/4,1/8,1/16}>Rate
slider2:depth=0.5<0,1,0.01>Depth

@init
phase = 0;

@block
// tempo is the host's, in beats per minute; rate in cycles per second
beats = 4 / (2 ^ div);
inc = 2 * $pi * (tempo / 60) / beats / srate;

@sample
gain = 1 - depth * (0.5 + 0.5 * sin(phase));
spl0 *= gain;
spl1 *= gain;
phase += inc;
phase >= 2 * $pi ? phase -= 2 * $pi;
```

#### C. A sandboxed wasm module with a fixed block contract

A community effect is a wasm module exporting a fixed contract:
`params() -> descriptor`, `prepare(sample_rate, max_frames)`,
`process(in_ptr, out_ptr, frames)`, `set_param(id, value)`, with its linear
memory fixed at instantiation and no imports but math.

- **Real-time:** no allocation if the memory is fixed and `memory.grow` is
  refused; the host calls `process` and enforces the deadline (fuel or epoch
  interruption in Wasmtime).
- **Process model:** in the `plugin-sandbox` child on desktop (Cranelift
  ahead-of-time at install, so no compile on the audio thread); in process
  on iPad with Pulley; the browser's own wasm in the AudioWorklet.
- **What people can build:** anything, in any language that targets wasm
  (Rust, C, Faust's wasm). The best reach, the hardest to author: a
  toolchain per language, and no import of an existing library.
- **Effort:** the runtime in the audio path, the contract, the toolchain story.
  It is also the natural **substrate** for D below.

#### D. A small DSP language of our own, compiled to safe code

A Faust-like or EEL-like language we define, compiled to the block contract
(to our own bytecode or to wasm).

- Same safety and portability as C, with a language we control.
- **Against it:** we would design, document and support a language with no
  users, when JSFX already is that small language and has thousands of
  effects. Not recommended.

### Side by side

| | A. graph | B. JSFX | C. wasm | D. own language |
|---|---|---|---|---|
| New code runs | none | EEL2: JIT on desktop; portable bytecode or wasm on iOS and the web | wasm | ours |
| Real-time | proved already | no alloc; loops unbounded → deadline outside | no alloc with fixed memory; fuel/epoch | as designed |
| Desktop process | in process | `plugin-sandbox` child | `plugin-sandbox` child | either |
| iPad | yes | no JIT: portable bytecode in process (or wasm), budgeted; measured first, go or no-go | Pulley | yes |
| Web | yes | ysfx+EEL2 portable as wasm | yes | yes |
| Existing library | Signal's blocks | large (REAPER community) | none as such | none |
| Licences | ours | Apache-2.0 (ysfx), zlib-style (EEL2), LGPL (Cockos stock) | runtime Apache-2.0 | ours |
| Face | binds macros | sliders → parameters, `GenericFace` | descriptor → parameters | as designed |
| First slice | ~3 PRs | the iPad measurement, then ~6 PRs (desktop), ~6 more (iPad, web) | ~8 PRs + toolchains | large |

### Recommendation

1. **First, the graph (A).** It needs no new runtime, runs everywhere, and
   gives the community most of what people ask a multi-effect for. It also
   becomes the way a community effect is packaged: a graph is a
   `chain-preset` with macros, so it rides phase 1's packages unchanged.
2. **Then JSFX (B), and similar EEL2-style scripts, as the first community
   code, running without a JIT on iOS and the web:** EEL2's portable bytecode
   interpreter, or compiled to wasm. It starts with the iPad measurement
   above (CPU cost per effect against the desktop JIT, against a threshold
   that decides go or no-go), then desktop inside `plugin-sandbox`, with the
   deadline and CPU budget enforced there, then iPad and the web. It has the
   permissive licences, the existing library, the small language we would
   otherwise invent (so not D), a format `plugin-host` already names, and it
   plays part of the Coco mix's JS effects as they are. Community JSFX are
   shared as source (`.jsfx` text in a package, kind `jsfx`) and compiled on
   each device; never as compiled code.
3. **The wasm block contract (C) only when** a second language (Faust, say)
   is wanted; it is the common way in, not a first step.

## Open questions, answered

All eight were answered by the owner on 2026-12-15. Each question is kept
with its answer; the design above already reflects them.

1. **Moderator role:** is the owner's own fts-auth account the only
   moderator, or should a second account be able to act when the owner is
   away?
   **Answer:** the owner moderates alone.
2. **Reports reach the owner how:** email to which address, and/or a Task
   inbox capture? (This proposal said email plus a page in FastTrackStudio.)
   **Answer:** reports reach the owner as a Task inbox item; no email.
3. **Default licence** offered on publish: CC-BY-4.0 for faces, themes and
   chart views and CC0 for presets, or one default for everything?
   **Answer:** one default licence for everything published, CC-BY-4.0
   (why it suits every kind: see Licences). Authors may pick another from a
   short list.
4. **Captures:** may people publish their own NAM captures and IRs to the
   community library (data, safe to run), or only share them by private link?
   **Answer:** NAM captures and IRs may be published publicly in the
   community library.
5. **Setlist media by link:** may a sharer allow "Keep the audio" (a full
   copy of multitracks to the receiver's storage), or should multitracks
   only ever stream from the storage servers?
   **Answer:** a shared setlist opens with the reference audio only by
   default. The sharer can grant permission for the full multitracks, and the
   receiver can then download everything. There is no copy protection, and no
   streaming-only rule.
6. **Follow updates for team items:** should a team's copy follow its
   source automatically (members always on the team's latest), unlike a
   person's copy, which only offers?
   **Answer:** yes. Team copies follow their original automatically, with a
   full version history so any version can be restored. A person's copy is
   still only offered updates.
7. **Planning Center first:** Services only, or also People and Check-Ins?
   And which side owns song order when both change it in one sync interval
   (proposed: Planning Center's kept, ours noted)?
   **Answer:** the proposed rule is confirmed (Planning Center's song order is
   kept, ours is noted). Services only at first.
8. **Community DSP:** agree with graph first, then JSFX desktop-first?
   **Answer:**
   - Every DSP must run on iOS (and the web).
   - Community DSP is JSFX (and similar EEL2-style scripts) after the block
     graph.
   - JSFX commits to running without a JIT on iOS and the web: EEL2's
     portable bytecode interpreter, or compiled to wasm.
   - An early measurement step: CPU cost per effect on an iPad against the
     JIT on desktop, with a threshold that decides go or no-go.
