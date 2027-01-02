# parameters

What a parameter is, for any processor, and **which** parameter, anywhere
in a project: one `Address` for everything that can be automated,
modulated, learned onto a controller, held by a person, or recalled by a
snapshot. Automation envelopes, control surfaces, MIDI learn, macro knobs,
mix snapshots, Signal's patch changes and the lighting controls all name a
parameter this way, and nothing else.

```rust
pub struct Address { pub holder: Holder, pub parameter: ParameterId }
pub enum ParameterId { Number(u32), Name(String) }
```

As JSON: `{"holder": {"slot": 7}, "parameter": "Main|amp.1|gain"}`,
`{"holder": "lighting", "parameter": "busk/1/effect"}`.

## The rules: every holder, every id form

| Holder | Who it is | Its parameter ids | Envelope values |
|---|---|---|---|
| `Track(id)` | a track's strip | the strip's names (`parameters::strip`): `volume`, `volume_pre_fx`, `trim_volume`, `pan`, `pan_pre_fx`, `width`, `width_pre_fx`, `mute`; `other/<CHUNK>` for a REAPER envelope nothing here names | plain |
| `Send(id)` | a send | `volume`, `trim_volume`, `pan`, `mute` | plain |
| `Master` | the master's strip | `volume`, `trim_volume`, `pan`, `width`, `mute` | plain |
| `Item(id)` | an item | `volume`, `pan`, `mute`, `pitch` | plain |
| `Take { item, lane }` | one take of an item (its comping lane) | `volume` | plain |
| `Slot(block)` | an effect block in a chain (built in, hosted, or a Signal instance), by its project-wide block id | a hosted plug-in's parameter: `Number(<its stable id>)` (CLAP `clap_id`, VST3 `ParamID`); a built-in's: `Name(<its id>)` (`threshold`); a block **inside** a signal chain on this slot: `Name("<layer>\|<block>\|<parameter>")`; the chain's macro knob: `Name("macro/<1..8>")` | normalized |
| `Project` | the project itself | what no track holds (its play rate) | normalized |
| `Lighting` | the lighting control system (Ignition's control surface), one per project | its controls by name, as the lighting plan (#844) publishes them | normalized |
| `Video` | the video system, one per project | its parameters by name, as the video plan (#891) publishes them | normalized |

A strip's values are its own units (a gain, a balance, semitones), so
"−6 dB" is one number everywhere. **Everything else is normalized, 0 to
1**: an envelope never needs a catalogue to be checked, and a processor
swapped for another keeps envelopes that mean "this far along the range".
Typed entry goes through the parameter's description either way
(`Parameter::parse`, then `normalize` off a strip: `automation::point_value`).

The named forms are built by `parameters::names` (`macro_knob(3)`,
`BLOCK_SEPARATOR`, `OTHER`) and by `signal::BlockParameter` for block
paths. A strip's names never hold `/` or `|`, so no form can be taken for
another.

## What each address survives

| Change | Strip parameter | Hosted plug-in parameter | Built-in / block in a chain | Macro knob | Lighting / video control |
|---|---|---|---|---|---|
| Reordering a chain, moving a block to another chain | — | kept: the block id is project-wide | kept | kept | — |
| Loading a preset into a block | — | kept: a preset changes values, not ids | kept | kept | — |
| Replacing the processor in a block | — | resolves again if the new one has that id; otherwise **unresolved, kept** | the same, by name | kept (a chain's eight knobs are always there) | — |
| A plug-in version with new or reordered parameters | — | kept: stable ids, not positions | — | — | — |
| The plug-in not installed on this machine | — | unresolved, kept, comes back when it is | — | — | — |
| Reordering tracks, sends or items | kept: ids, not positions | — | — | — | — |
| The show or video system changing its controls | — | — | — | — | resolves by name, unresolved when gone, kept |

**Unresolved is never dropped.** `Catalogue::describe` answers
`Err(Unresolved::NoHolder | NoParameter)`; what points at the address
keeps it, is not played, and is shown with what it was last known as
(`Resolution::Unresolved { last_name, last_unit }`). Removing the holder
itself (deleting the track or the block) is the project's rule, not this
crate's.

## The four things other plans asked about

- **A Signal block's parameter** on a rig: the rig is a track's Signal fx,
  an effect block with id `B`. Its amp block's gain in the main layer is
  `Address { holder: Slot(B), parameter: Name("Main|amp.1|gain") }`
  (`signal::BlockParameter { layer: "Main", block: "amp.1", parameter: "gain" }.address(Holder::Slot(B))`).
  A chain held directly by a strip (not in a slot) uses that strip's holder
  instead (`Track(t)`), as `BlockParameter::address` already takes any holder.
- **A rig macro**: knob 3 of that rig is
  `Address { holder: Slot(B), parameter: Name("macro/3") }`
  (`names::macro_knob(3)`). As a parameter it is automated, learned and
  held like any other; as a source it drives its targets (Signal's).
  A patch change item maps onto the same rig by the same holder.
- **A hosted plug-in's parameter**: `Address { holder: Slot(B), parameter: Number(<clap_id>) }`.
  Its catalogue is the plug-in host's `parameters(instance)`, which lists
  by stable id. The engine resolves an envelope's number to the plug-in's
  place by that list on the control side (`studio-engine`'s
  `automate::place_of`); a number no parameter has as an id is read as a
  place, which is how REAPER's files and the saves before stable ids
  number them (and what every plug-in whose ids are its places means
  anyway). A built-in's named parameter resolves the same way, by its
  contract's list.
- **A lighting control**: `Address { holder: Lighting, parameter: Name("<control>") }`,
  values normalized; a choice (which effect a busk slot plays) is a
  `Unit::Choice` parameter whose envelope steps between choices. The
  lighting plan names the controls (#844, #925); this table only fixes that
  the control system is one holder and its controls are names, so
  automation "picks those effects" on the surface a hand can then override.

## The catalogue

`Catalogue` (`list(holder)`, `describe(address)`) says what is at an
address: its name, unit, range, taper, steps, and text and parse. The
strip's list is fixed (`strip::describe`, `strip::list`); the plug-in
host, signal chains, lighting and video each answer for their own holder,
and the engine's assembly joins them. `parameters-fake` is a catalogue in
memory for tests; `parameters-conformance` is what every catalogue
promises (each listed parameter describes as listed and is valid, text
reads back as itself, an unknown id is unresolved).

## What a setting does, and the numbers people read

Every parameter of ours also says what it does in one line (`about`,
given by its contract's `about.rs` through `parameters::described`), and,
where a song holds something else than the editor shows, how the two
relate (`reading`): `shown(held)` and `held(shown)` go between them,
`text` and `parse` always speak the shown one. Two differ today: the
EQ's `q_#` is held 1.414 times the Q shown (1 is a Butterworth band,
Q 0.707), and the modulation's `rate` is held as its knob's place and
shown in hertz. What a song holds, and so what it sounds like, is the
same as before; only what a person reads and types is the shown number.
