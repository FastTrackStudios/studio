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
| Kazrog KClip3 | 3 (Drums, kick Sum, Bass) | `limiter` as a clipper (Character 0: a hard clip) | its state: ceiling 0 dB, input 0 dB, mix 100 %, one band |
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

## Next

1. A Pro-C 3 licence on battleship (the owner), then the whole mix
   again, and KClip3 and Silencer judged through it.
2. ~~A plug-in that loads but puts out only silence is said.~~ Done
   (`silence-watch`): the engine's report names each hosted plug-in that
   hears sound and answers with silence for 2 s, once
   (`Engine::silent_plugins`). On airlock it names the ten FabFilter
   instances first in their chains (Pro-Q 4 on coco slates, Bass,
   Acoustic, BGVs…, Pro-MB on INST BUS).
