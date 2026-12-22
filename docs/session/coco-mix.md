# The Coco mix in Session, on a Mac

The Coco Jones mix (see [the gap list](coco-gap-list.md)) opened in Session on
a Mac that has FabFilter but none of the mix's other third-party
plug-ins, with Signal's own blocks in their place. Ozone stays bypassed,
as in every comparison.

## What runs

Opened with plug-ins hosted (`engine serve --plugins
/Library/Audio/Plug-Ins/CLAP`, VST3 from the system folders), every
FabFilter instance loads (108 instances made). That leaves 20 plug-ins with
no host, each replaced by a block of Signal's
([`coco-mix/stand-ins.json`](coco-mix/stand-ins.json)):

| Plug-in | Instances | In its place | Settings from |
|---|---|---|---|
| Black Salt Silencer | 6 (kick In/Out, snare Top/Bottom, T1, T2) | `gate`, Drum style | [drum-gate.md](drum-gate.md), measured against Silencer on all six |
| Kazrog KClip3 | 3 (Drums, kick Sum, Bass) | `eq`, its output lifting the signal to the clip, then `saturation`, Clip, its output bringing it back down: a hard clip at KClip3's threshold | its state: thresholds −11.3, −21.6 and −16.4 dB, Drums' output +2.8 dB; measured against the real KClip3 on a test signal (below) |
| ValhallaRoom | 2 (Kick Ambient, Snare Room) | `reverb`, Room | its state (decay, pre-delay, size); times by ear |
| ValhallaVintageVerb | 2 (Snare Plate, Tom Gated Verb) | `reverb`, Plate and Non-Linear | its state and preset; times by ear |
| LiquidSonics Seventh Heaven | 5 (Electric, Acoustic Verb, BGVs, Long, ICU Ending) | `reverb`, Room, Chamber, Plate and Hall | its state isn't readable: by ear, mix 100 % on returns |
| Soundtoys Little AlterBoy | 1 (Oct-) | `pitch`, −12 semitones, PSOLA | its role |
| Soundtoys Decapitator | 1 (Drive) | `saturation`, Tape | its role; its state isn't readable |

A replaced block keeps its place, bypass, wet, sidechain key and pins
(`effects.replace_block`). Kick Out and Snare Bottom stay keyed by Kick In
and Snare Top's sends into their channels 3/4, now through the gate's
Sidechain switch.

## Doing it

With the project open in an engine:

```sh
python3 -I docs/session/coco-mix/apply.py                # STUDIO_ENGINE, default http://127.0.0.1:7410
python3 -I docs/session/coco-mix/apply.py --skip-absent  # an earlier version, without some of them
python3 -I docs/session/coco-mix/apply.py --only "Silencer,KClip3,Seventh Heaven,Seventh Heaven (VST2),Little AlterBoy,Decapitator"  # where Valhalla runs
```

It finds each block by its track's name and the plug-in in it, changes
nothing unless each is found exactly once, and applies them as labelled
undo steps (a batch holds 64 actions). Then `engine save`.

## Pictures

The real Session window, headless (`studio-harness`, [`coco-mix/coco.harness`](coco-mix/coco.harness)),
on the session saved after `apply.py` (its media paths made absolute: the
harness copies only the session's text):

```sh
cargo build -p studio --features showcase --bin studio-harness
target/debug/studio-harness docs/session/coco-mix/coco.harness --session <folder> --screenset Session --size 2560x1440 --out <dir>
```

![Kick In's chain in the inspector: the gate where Silencer was](coco-mix/kick-in-inspector.png)

![The mixer: each strip's inserts, the stand-ins named for what they replace](coco-mix/mixer.png)

## Against REAPER

The reference is REAPER on the Mac the mix was made on, Ozone bypassed
(`reaper-mac-noozone.wav`, 30.5–958.71 s, from `coco-render-noozone.RPP`
of 2026-12-15; the project has changed since, so the comparison opens that
version: `apply.py --skip-absent` replaces the 16 of the 20 that it has).
[`coco-mix/compare.py`](coco-mix/compare.py) measures it as the gap list
did: REAPER against its own second render leaves −21.0 dB (worst 10 s
−12.0 dB at 910 s), the floor for any whole-mix comparison.

**On airlock, FabFilter's plug-ins put out silence** (no licence there),
so the comparison runs on battleship, where FabFilter and Valhalla run
through yabridge. There Pro-C 3 alone has no licence, and Session's
report says so: every instance "puts out only silence while it hears
sound". It sits on kick, snare, toms, the Drums bus, Bass, Acoustic and
the lead, so Session's mix runs with Pro-C 3 bypassed
(`noozone-noproc.RPP`: a copy with its 78 lines bypassed). Battleship
hosts Valhalla, so only Silencer, KClip3, Seventh Heaven and the
Soundtoys are stood in (`apply.py --only …`).

**The whole mix**, 30.5–958.71 s, 48 kHz (Session's whole-song render
against REAPER's on the Mac):

| Session | against | Level, B−A | Bands B−A, 250 Hz–16 kHz | Residual |
|---|---|---|---|---|
| no stand-ins, no Pro-C 3 | REAPER, unhostables and Pro-C 3 offline (`reaper-mac-hostable-noproc`) | +0.40 dB | −0.0 to +0.2 dB (63, 125 Hz: +1.2, +0.8) | **−11.0 dB** |
| no stand-ins, no Pro-C 3 | REAPER, everything but Ozone | +1.53 dB | +1.1 to +1.9 dB | −6.3 dB |
| **stand-ins**, no Pro-C 3 | REAPER, everything but Ozone | **+1.07 dB** | **−1.2 to +1.0 dB** | −6.2 dB |

Like for like, Session plays the hostable mix within 0.4 dB and 0.2 dB in
every band from 250 Hz up; what's left low is REAPER's `np` render having
taken the JSFX offline too (kick In's 61-sample alignment, the overheads'
volume and pan), which Session plays. Against the full mix, the stand-ins
bring the level and the colour toward REAPER's; the residual stays where
the missing Pro-C 3 and reverbs that can't null leave it (REAPER against
its own second render: −21.0 dB).

**Each family's contribution** (REAPER: its full render less the render
with that family offline, `renders/voyager/off/`; Session: every stand-in
less every stand-in but that family's; 600–660 s; `contrib.py`):

| Family | REAPER / Session, against the mix | Bands, Session − REAPER | Correlation |
|---|---|---|---|
| Seventh Heaven (first guess) | −14.9 / −11.4 dB | +0.9 to +3.2 dB, even | +0.27 |
| Seventh Heaven, decays 0.45× | −14.9 / −13.0 dB | +0.0 to +2.0 dB | +0.38 |
| Little AlterBoy | −19.2 / −19.1 dB | −0.2 to +1.2 dB above 250 Hz | +0.13 |
| Decapitator | −19.9 / −18.9 dB | −0.5 to +1.1 dB above 250 Hz | +0.09 |
| Decapitator, output −4 dB | −19.9 / −19.4 dB | −1.3 to +0.7 dB above 250 Hz | −0.03 |
| KClip3 | −19.1 / −18.8 dB | −0.3 to +1.5 dB at 250 Hz–4 kHz; lows far under | +0.18 |
| Silencer | −5.2 / −16.9 dB | −5 to −24 dB | +0.61 |

Tuned from it: Seventh Heaven's stand-ins were 3.5 dB too loud in every
band, a level, not a colour; the reverb's post-EQ keeps its loudness by
design and a return can't take a lower mix (the dry would leak in), so
their decays went to 0.45× the first guess (shorter changed nothing
more; a smaller space, size 0.3, made it 1.3 dB louder, a larger, 0.7,
0.3 dB: the default 0.5 kept). Decapitator's output went from −3 to
−4 dB. The Soundtoys stand-ins land within a dB above 250 Hz. KClip3's
lows and Silencer's contribution can't be judged here: both sit before a
Pro-C 3, which REAPER's renders compress through and Session's bypass.

**What the stand-ins do**, measured with the hosted plug-ins bypassed
(after each track's effects, before its fader):

| Track | Stand-in | 120–140 s, rms on / bypassed | Peak on / bypassed |
|---|---|---|---|
| Kick In | gate | −38.9 / −38.4 dBFS | −11.0 / −11.0 |
| Kick Out | gate, keyed by Kick In | −45.7 / −42.2 | −17.3 / −16.4 |
| Snare Top | gate | −59.8 / −54.2 | −25.7 / −22.2 |
| Snare Bottom | gate, keyed by Snare Top | −68.7 / −61.5 | −31.4 / −31.3 |

The hits pass and what's between them goes, as [drum-gate.md](drum-gate.md)
measured against Silencer. At 600–610 s the Seventh Heaven returns (Long,
Acoustic Verb) are 4.4 and 4.7 dB above the dry sound they passed before,
and the clippers take nothing off the bass (−33.0 dBFS both).

## On Voyager, with Pro-C 3 (2026-12-21)

Voyager is the Mac the mix was made on. Every plug-in in the mix is
licensed there, Pro-C 3 included. Only two kinds can't be hosted: REAPER's
own VST2 instruments (ReaSamplOmatic5000, ReaSynth), and Seventh Heaven's
VST2 copies, which take their stand-in (`apply.py --only "Seventh Heaven
(VST2)"`). The runs are copies of the Coco project and of the 62 media files
it plays, under `/Volumes/dev-drive/coco-compare-session/`. Each run is a
fresh engine (`run.sh`), with plug-ins started two at a time
(`FTS_PLUGIN_HELPERS=2`, Voyager's watchdog) and the engine stopped if
either disk falls below 2 GB free.

**Like for like, the whole song**, 30.5–958.71 s: Session's render of
`ref-hostable.RPP` against REAPER's (`reaper-mac-hostable.wav`). It's the
same project, with the plug-ins Session couldn't host on battleship taken
offline in both, and Pro-C 3 on in both.

| Session | Level, B−A | Bands B−A | Residual |
|---|---|---|---|
| main, 1024-frame blocks | +0.06 dB | −0.0 to +0.2 dB (63, 125 Hz: +0.2) | **−20.3 dB** |
| the same, against REAPER with Pro-C 3 off (`reaper-mac-hostable-noproc`) | −0.75 dB | −1.1 to +0.6 dB | −9.8 dB |

That is REAPER's own run-to-run floor (−21.0 dB): Session plays the mix as
REAPER does. Pro-C 3 is really compressing. Session's render sits 0.75 dB
under REAPER's with Pro-C 3 off, and REAPER's own Pro-C 3 makes 0.81 dB of
difference there, in the same shape across the bands. On battleship,
without Pro-C 3, the like for like was −11.0 dB.

**Every plug-in real** (`ref-noozone.RPP`, 600–660 s, against
`reaper-mac-noozone.wav`): +0.10 dB, every band within 0.2 dB, residual
−14.4 dB. The REAPER instruments Session can't host are what's left.

**The stand-ins, judged through Pro-C 3** (600–660 s; `contrib.py`. Each
family's contribution is REAPER's full render less its `off-` render, and
Session's render less its render with the family bypassed):

| Family | REAPER / Session, against the mix | Bands, Session − REAPER | Correlation |
|---|---|---|---|
| Silencer, the real one in Session | −5.2 / −5.3 dB | −0.3 to +0.5 dB | +0.96 |
| Silencer's stand-in (`gate`) | −5.2 / −5.4 dB | −0.4 to +0.0 dB | +0.97 |
| KClip3, the real one in Session | −19.1 / −18.8 dB | −0.1 to +1.2 dB | +0.30 |
| KClip3's stand-in (`limiter`, character 0) | −19.1 / −19.3 dB | 250 Hz–4 kHz: −0.4 to +0.7 dB; 63 Hz −31.9, 125 Hz −6.9, 8 kHz −4.3, 16 kHz −12.6 | +0.12 |
| KClip3's stand-in, character 0.5 | −19.1 / −19.6 dB | as character 0 | +0.12 |
| KClip3's stand-in, character 1 | −19.1 / −19.9 dB | as character 0 | −0.04 |
| **KClip3's stand-in, a clip at its threshold** (`eq` into `saturation`, Clip) | −19.1 / −19.2 dB | −0.7 to +0.9 dB, every band (63 Hz −0.1, 16 kHz −0.7) | +0.04 |

Silencer's stand-in needs no more tuning: through Pro-C 3 it matches
REAPER's Silencer as closely as the real one does. (On battleship it
looked far off only because Pro-C 3 was bypassed there.)

KClip3's first stand-in clipped at 0 dBFS. But each instance clips at a
**threshold** its state holds (`threshold`: Drums −11.3 dB, then its
`outGain` +2.8 dB; kick Sum −21.6 dB; Bass −16.4 dB), which the first
reading missed. Played a test signal (a sweep at −30 and +6 dBFS, and 60 Hz
and 1 kHz tones from −30 to +12 dBFS, on a test project per instance:
its KClip3 block, as the project holds it, on one track), the real KClip3
is flat under its
threshold and squares every tone off at it: a hard clip, oversampled (a
1 kHz tone 28 dB over its threshold peaks 2 dB above it), with its output
gain after. The stand-in is that clip: a flat EQ lifting the signal to
Saturation's Clip ceiling, the clip, and the Clip's output back down by as
much (plus Drums' +2.8 dB). `apply.py` adds the second block (an entry's
`then`). Against the real KClip3 on the test signal, every 60 Hz peak is
exact, and the residual is −19.0, −18.6 and −18.7 dB; what's left is
KClip3's oversampling. In the mix, its contribution now matches REAPER's
in every band, as closely as the real KClip3's does in Session, and the mix
with the stand-in against the mix with the real KClip3 leaves −20.2 dB, the
floor between any two renders of it. (Saturation's Clip had a coupling
filter after it, as its analogue profiles have, that lifted a clipped 60 Hz
tone 1.9 dB past its ceiling; a digital profile now has none.)

**Render time**, the whole song, release build. REAPER renders it in 5–6
minutes on Voyager.

| Build | Blocks | Voyager, every plug-in | airlock, no third-party DSP |
|---|---|---|---|
| main | 256 | not run at full priority | 1,130.9 s |
| main | 1024 | 425.8 s | 305.8 s |
| #1606 | 256 | 480.3 s | 470.8 s |
| #1606 | 1024 | **273.8 s** | 184.1 s |

#1606 stopped the engine busy-spinning in an offline render: the wait
on a sandboxed plug-in, the graph workers' watch, and the loudness meters.
Its render is the same as main's (−0.00 dB, residual −21.8 dB, the floor),
and so are 256 and 1024 blocks. The figures and where the time went are
on #995.

## Next

1. ~~A Pro-C 3 licence on battleship (the owner), then the whole mix
   again, and KClip3 and Silencer judged through it.~~ Done on Voyager
   instead (above): Silencer's stand-in holds; KClip3's is a clip at
   its threshold now, and matches.
2. ~~A plug-in that loads but puts out only silence is said.~~ Done
   (`silence-watch`): the engine's report names each hosted plug-in that
   hears sound and answers with silence for 2 s, once
   (`Engine::silent_plugins`). On airlock it names the ten FabFilter
   instances first in their chains (Pro-Q 4 on coco slates, Bass,
   Acoustic, BGVs…, Pro-MB on INST BUS).
