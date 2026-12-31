# Opening other DAWs' projects

| Crate | Kind | What it does |
|---|---|---|
| `rpp` | library | REAPER's `.rpp`, read into types and written back |
| `rpp-to-project` | library | a `.rpp` opened as Studio's project: the actions that make it, and what isn't carried, said |
| `dawproject-to-project` | library | a `.dawproject` opened as Studio's project, and what isn't carried, said |
| `daw-convert` and its crates, in [`../convert`](../convert/README.md) | library | Pro Tools, Ableton Live, Logic Pro, AAF and DAWproject written out as `.rpp` |
| `pro-tools`, `ableton`, `logic`, `interchange` (AAF, DAWproject) | library | those formats' readers |

Open (File, `project_file.open`, `studio <file>`) takes each of them by its
ending (`project_import::ImportSource`): a `.dawproject` through
`dawproject-to-project`, every other program's through `daw-convert` and then
`rpp-to-project`. What isn't carried is listed as it opens. The project stays
as it was; media kept inside a `.dawproject` is put in `<song> Media/` beside it.
A `.logicx` is a folder and opens as one file does. A Live set (or any of
these) that holds a whole show is made a session a song with
`studio split-show <show> <folder>`.

Plug-ins: a VST3, CLAP or VST2 keeps its state. From Pro Tools, only the
plug-ins that write one patch in every format do
(`daw-convert-protools/src/plugin_state.rs`). An amp modeller's state names its
model, so a computer without the plug-in plays the model in Studio's own amp.

Not carried from old Studio, by decision: running inside another DAW's process
as its extension. Studio reads and writes the other DAW's files, and its own
plug-ins talk to a host over the `com.fasttrackstudio.*/1` CLAP extensions,
whose identifiers are old Studio's byte for byte
(`features/engine/plugin-hosting/clap-extensions/src/sys.rs`).

## The corpus

What any claim below rests on: every `.rpp` in this tree (REAPER's
reference sessions, `rpp`'s fixtures and resources) and old Studio's
(`git show 6985ad98f:…`, 40 files), 25 different files in all. 11 of them
were saved by REAPER itself (7.42 to 7.75, Linux and macOS: the header
names the build); the other 14 were written by hand or by a tool
(`"7.0"`, `"7.0/fixture"`, `"7.0/test"`), so they can't say what REAPER
writes. A field is **settled** when REAPER's own documentation says so
for certain, or a REAPER-saved file shows it varying in a way only one
reading explains; otherwise it's **unverified**, said so, and not guessed
at further.

## What was guessed, checked

| Field | Reading now | Settled by | |
|---|---|---|---|
| Every colour (track `PEAKCOL`, item `COLOR`, `MARKER` and region) | `0x01BBGGRR`: red in the low byte, `0x0100_0000` set when one is chosen; no flag is none, never black | `rpp`'s builder's own note; the golden template's regions read so make every chorus red (`#c94540`), read the other way blue | settled |
| `FADEIN`/`FADEOUT` field 3 | the automatic crossfade's length, which is what plays; field 2 keeps the manual length. Was read as the fade's curve | vienna_couch: in all 17 crossfades it equals the item's overlap with its neighbour to the last digit | settled |
| `FADEIN`/`FADEOUT` field 1, and which field is the curve | field 1 is the shape (REAPER also writes `1.1` there on automatic crossfades: a curve of its own, close to equal power, a quartic fitted to 3e-8; `5.1` plays as 6, other tenths as their whole number); field 6 is the curve (`D_FADEINDIR`), which bends any shape; field 4 changes nothing; the curve isn't carried | a REAPER 7 render of a constant signal through every shape and field: the levels are in `item`'s `a_fades_shape_is_drawn_as_reaper_plays_it`; at curve 0, shapes 2–4 are straight lines | settled |
| Item `BEAT 2` | "beats (position only)" (`ItemTimebase::BeatsPositionOnly`), was `Unknown(2)` | ReaScript's `C_BEATATTACHMODE` (-1 default, 0 time, 1 beats, 2 beats position only) | settled |
| Project `PANLAW` | a gain at the centre, a fraction (1 = 0 dB, 0.5 = -6 dB), carried as the mixer's project law; was read as a whole number and dropped | ReaScript's `D_PANLAW`; every REAPER-saved file writes `1` | settled |
| Track `VOLPAN` field 3 | the track's pan law (-1 = the project's) | every REAPER-saved track writes `VOLPAN v p -1 -1 1`: that rules out width (whose default, 1, REAPER would write), not a pan law; no file varies it | unverified |
| Track pan mode, width, dual pan | not read | no REAPER-saved track writes a line for them: where REAPER keeps them can't be seen here | unverified |
| `MASTERHWOUT` field 3 (a level?) | dropped | every file writes `MASTERHWOUT 0 0 1 0 0 0 0 -1` | unverified |
| Group names | not read | no file here names a group | unverified |
| Item `GROUP` | the item group (carried to `Item::group`); wasn't read at all | vienna_couch: each group is one section's stems, all starting together | settled |
| Item `LOCK`, item `<NOTES>` | not read | no file here has either on an item | unverified |
| `C_AUTOSTRETCH` | not read | no file here has it | unverified |
| MIDI `e` and `Em`/`em` | `e` selected, `m` muted (`MidiEvent::selected`, `muted`), written back as read; a muted note-on carries the note muted. `Em` used to fall out of the event list, and its delta with it, moving every later event early | vienna_couch writes one note `e` (on and off); no file has `Em`: the muting is ReaScript's, unseen here | `e` settled, `m` unverified |
| Take markers (`TKM`) | source positions, durations, colours and ratings on lanes | synthetic range and rating tests | covered |
| `TAKECOLOR` | enabled RGB on the take, or on the source of the playing item | lane and active take tests | covered |
| `SOURCE CLICK` | native click notes at the project tempo, with the built-in sound | custom samples and source-specific patterns are not reproduced | partial |
| Negative lengths | muted at the original position, with the absolute length for recovery | negative split fragment test | covered |
| `RECPASS` | read, not carried | the takes-lanes template numbers passes 1 to 5 across its lanes; nothing in the project holds a recording pass | not carried |
| `POOLEDEVTS` (pooled MIDI) | edits to notes and events follow the shared source ID | synthetic shared-source edit | covered |
| `LANESOLO` with several lanes playing | the first lane chosen | every file writes `LANESOLO 1 0 0 0 0 0 0 0` | unverified |
| A take at another rate than its item's | plays at the item's, noted | no contract holds a take's own rate | not carried |

## Read, written, read again

`rpp` reads a file the same every time and writes back what it read:
for every fixture (and every file under `RPP_CORPUS`: run so over old
Studio's 40 too, 25 different files in all), parse → `to_rpp_string` → parse gives the same project, by
`==` and in serde's form (`rpp/tests/corpus.rs`). The reader keeps some
fields coarser than REAPER wrote them (`PLAYRATE 1 0 0.25 4`'s third
field as a whole number; `MASTERTRACKVIEW` and others likewise), and the
writer writes what was kept; the chunk tree (`read_rpp_chunk`,
`stringify_rpp_node`) is the byte-faithful copy.

Studio's own project is written out by `project-to-rpp` and, for every
other DAW, `project-to-dawproject` ([`../export`](../export)), each the
other half of its reader here.

## What still isn't carried

The measure of a faithful open: everything `rpp-to-project` says it
leaves out (`NotCarried`), over every `.rpp` in the tree.

<!-- not-carried:start (generated by rpp-to-project/tests/not_carried.rs) -->

Over the 33 different `.rpp` files in the tree (`rpp`'s resources and fixtures, the reference sessions):

| not carried | fixtures | why (the importer's words, for one) |
|---|---|---|
| `no_audio` | 3 | no audio to play (none): left out |
| `parameter_modulation` | 1 | "VST: ReaEQ (Cockos)"'s parameter Gain Low Shelf is modulated by an LFO: it plays unmodulated |

<!-- not-carried:end -->
