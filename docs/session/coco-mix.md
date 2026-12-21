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

**Not yet comparable on airlock: FabFilter's plug-ins put out silence
there.** Every chain with a FabFilter instance measures exact zero after
its effects (`listen.measure_mix`, 600–605 s), whatever comes before it:
the BGVs bus holds only a Pro-Q 4 and measures −200 dB while its own
track (bgv L) measures −44 dB. The plug-ins load and run (108 instances,
no errors) but have no licence on airlock (no licence file beside their
presets), as Pro-C 3 had none in battleship's Wine prefix. So Session's
whole render of the mix on airlock is −86 dBFS (one track's noise) against
REAPER's −19.9 dBFS. With FabFilter licensed on the machine that renders,
the comparison is `compare.py reaper-mac-noozone.wav song.wav --a-at 30.5 --b-from 30.5`.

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

1. A FabFilter licence on the rendering machine (the owner), then the
   whole-mix comparison above, and the stand-ins' settings matched by ear
   against REAPER's render where their state can't be read (Seventh
   Heaven, Decapitator).
2. ~~A plug-in that loads but puts out only silence is said.~~ Done
   (`silence-watch`): the engine's report names each hosted plug-in that
   hears sound and answers with silence for 2 s, once
   (`Engine::silent_plugins`). On airlock it names the ten FabFilter
   instances first in their chains (Pro-Q 4 on coco slates, Bass,
   Acoustic, BGVs…, Pro-MB on INST BUS).
