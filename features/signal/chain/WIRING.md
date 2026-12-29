# Wiring `signal` into the project

Two changes this branch states but doesn't make, because the files they touch
belong to other workers right now (`features/project/document/**`,
`features/control/actions`, `features/engine/graph/**`, the importers and the
view-models): **a track's effects become a `signal` chain** (replacing
`fx-chain`), and **an automation envelope points at a `parameters::Address`**
(replacing `automation::Target`). The pieces they stand on are done and tested
here:

| Piece | Where | Tested by |
|---|---|---|
| a chain, its actions and rules | `signal` (`Chain::apply`, `ChainAction`) | `signal/src/tests.rs` (one per action and refusal, a property test) |
| a flat serial chain ⇄ `fx-chain` slots | `signal-fx-chain` (`chain_of`, `slots_of`, `block_of`, `slot_of`) | round trips both ways |
| each `FxAction` as a `ChainAction` | `signal-fx-chain::chain_action` | property test: the same edits on either side leave the same chain, refused together |
| `Target` ⇄ `Address` | `automation` (`Target::address`, `Target::from_address`) | every target round-trips |
| old saved states and rig presets | `signal/tests/old_data.rs`, `signal-model/tests/to_signal.rs` | fixtures written before the move |

## 1. A track's effects are a signal chain

### What it is

Every owner `fx-chain` knows (`fx_chain::Chain`: a track, a track's input, an
item, the master, the monitoring chain) gets one `signal::Chain` instead of a
list of slots. A plain list of effects is a chain of one layer, `Main`, whose
blocks are the slots in order. Each field maps one to one
(`signal-fx-chain/src/lib.rs` has the table): the slot's id becomes the block's
id (written in decimal), the effect id becomes the block's processor
(`BlockKind::processor()` is that same `PluginId` text). `enabled` becomes
`!bypass`, `offline` becomes `unloaded`, and `wet`, `state` and `name` carry
over as they are. The values set by index become numbered keys holding
normalized positions.

**Ids stay global numbers.** In `fx-chain` a `SlotId` is unique across the
whole project (`FxError::SlotExists`), and automation, mix snapshots and
control surfaces address an effect's parameter as `Holder::Slot(id)`. Keep
that. In a project chain every block's id is a decimal `u64`, unique across
every chain in the project. Its parameters' address stays
`Address::new(Holder::Slot(id), parameter)`. A numbered parameter is
`ParameterId::Number(index)`, as today. A built-in's named parameter is
`ParameterId::Name(id)`, which slots couldn't hold. The `layer|block|param`
names (`signal::BlockParameter`) are for a chain whose blocks aren't project
slots: a Signal instance's own chain, a rig.

### The steps, in order

**Where it stands, and the rest in order (written on `rw/contracts-close`).**
Done (`rw/wire-remaining`, `rw/contracts-close`):
- the contract `effect-chains` (`features/project/fx-chain/effect-chains`):
  `Owner`, `OwnedChain`, `EffectChains` in owner order,
  `EffectsAction { owner, #[serde(flatten)] action }`, `EffectsError`,
  `EffectsQuery`, `AnalysisRequest`;
- the mapping in `signal-fx-chain` (`chains_of`, `fx_chains_of`,
  `effects_action`), property-tested both ways;
- storage, beside the slots: `loro_project::{write_effect_chains, read_effect_chains}`,
  where an old document's slot records read as flat chains;
- text, beside the slots: `session_text::{chains_to_text, chains_from_text}`;
- the table's `effects.*`, `effects_read.*` (served, through `chains_of`),
  `analysis.*` and `presets.*`.

**Start only once `rw/effects-all` has landed** (it adds a registry line and
an `-engine` per effect in `apps/studio/engine-assembly/src/effects.rs` and the graph).
Re-run `grep -rnE 'fx_chain::|FxChains|FxAction|ChainSlots|\.fx\b' --include=*.rs`
first: the line numbers below are `rewrite` at `9e3f22197`, plus this branch.
One branch, one step per numbered item, each gated.

1. **`effect-chains`: the move across owners.** Add
   `MoveBlockToChain { id: u64, to: Owner, layer: String, at: Option<u32> }`.
   Put it in an enum beside `EffectsAction` or as a second struct; it is the
   one `FxAction` that spans two chains. Its rule: remove from the one chain,
   add to the other, ids still unique. Test it against
   `FxAction::MoveEffect { chain: Some(_) }` in `signal-fx-chain`'s property
   test, which today skips it (`MappingError::AcrossChains`).
2. **`mix-snapshot`** (`src/lib.rs` 43, 154–317, 403–462):
   - `Mix::fx: &FxChains` becomes `effects: &EffectChains`.
   - `Snapshot::fx: BTreeMap<SlotId, FxMix>` becomes a map by block id. Each
     entry holds `{ bypass, wet, params: BTreeMap<String, f64>, state }`.
   - Recall emits `EffectsAction`s: `BypassBlock`, `SetBlockWet`,
     `SetBlockParameter`, `ResetBlockParameter`, `SetBlockState`.
   - `Change::Fx(FxAction)` becomes `Change::Effects(EffectsAction)`.
   - Old snapshots: read `fx` keyed by slot id as block ids. The numbers are
     the same, and a slot's `ParamValue { index }` is the parameter key
     `index.to_string()`.

   Then **`mix-variants`** (`src/lib.rs` 51, 409, 531, 840, 885, 1056): only
   its `Mix` and `Change` uses follow.
3. **`project`** (`src/lib.rs`):
   - **State:** `ProjectState::fx` (88) becomes `effects: EffectChains`.
   - **Parts (173):** gains `effects: Vec<OwnedChain>`. It keeps
     `#[serde(default)] fx: Vec<ChainSlots>` for descriptions written before.
     `From<Parts>` uses `effects` when there are any; otherwise it uses `fx`
     through `chains_of`. `project` is a contract and can't call that, so the
     reader does the mapping instead: `loro-project` and `session-text` hand
     `project` chains.
   - **Rules:** `settle` (355) takes
     `effects.with_owners(|owner| self.has_chain_owner(owner))`.
     `has_target`'s `Target::Parameter { slot }` (405) checks
     `self.effects.block(slot.0)`. The `Mix` built for snapshots and variants
     (485, 610) passes `&self.effects`.
   - **Actions:** `ProjectAction::Fx(FxAction)` (934, 1149) becomes
     `Effects(EffectsAction)` plus the move from step 1. `ProjectError::Fx`
     becomes `Effects(EffectsError)`, with the undo names.
   - **Build and clear:** `building_actions` gives one `ReplaceChain` per
     owner. `clearing_actions` gives `ReplaceChain { chain: new_chain(owner) }`,
     which drops the chain.
   - The `apps/studio` app's exhaustive `named()` match gets the new variant.
     That file belongs to the studio app worker: send them the one line.
4. **`project-conformance`** (`src/lib.rs` 8, 86–120, 277, 746): write each
   `FxAction` example as the `EffectsAction` that `effects_action` gives it,
   literally, one to one.
5. **`loro-project`**:
   - `view()` (454–470) reads `read_effect_chains(doc, …)`, which already
     falls back to slot records.
   - `write()` (910–927) calls `write_effect_chains` and stops writing
     `EffectRecord`s.
   - Decide, and test, what a document holds while an old copy still edits
     it. Recommended: signal records win once any exist, and the reader
     merges a slot record whose block id the chains lack. Two people's edits
     to two blocks already merge (tested).
6. **`session-text`**:
   - **Write:** `write.rs` (1034) writes `effects` from the chains: a flat
     chain as today's lines, the rest as `signal-chains` lines. Fold
     `chains_to_text` into `to_text`.
   - **Read:** `read.rs` (870, 1142, 1220, 1869–1872, 1944) reads both
     sections into `parts.effects`. Add `signal-chains` to `SECTIONS`. Fold
     in `read_chains`.
   - **Keep:** `lib.rs` `kept` (125–141, 229–231) works by block ids.
   - **Diff:** `diff.rs`'s effect plan (980–1011) and `slot_edits`
     (1445–1481) become a block diff. Each slot edit becomes the
     `EffectsAction` that `chain_action` maps it to, one text edit one action.
     A non-flat chain changed is a `ReplaceChain`.
   - **Tests:** the random generator and the README example follow. Old
     `.session` files read unchanged; that's a test.
7. **`rpp-to-project`** (`carry.rs` 9, 341–421): build slots as now, then
   `chain_of` (REAPER's chain is flat). **`track-template`** (`lib.rs` 53–385):
   `TrackTemplate::fx: Vec<Slot>` becomes a `signal::Chain`, with old
   templates read through `chain_of`.
8. **The views**: `mixer-view-model` (170–332) lists and counts a chain's
   blocks. `timeline-view-model` (280, 328–329) changes `project.fx.slot(id)`
   to `project.effects.block(id)`.
9. **The table** (`features/control/actions/actions/src/lib.rs` 934): remove
   the `Fx("fx", …)` group. `effects.*` maps through `Action::project()` to
   `ProjectAction::Effects`. In `coverage.tsv`, re-point the `FX_*` rows and
   `fx_set` to `effects.*`, as section 1 above says.
10. **`project-graph`** (`src/lib.rs` 47, 71, 174): `in_graph` walks each
    chain's `Main` layer.
    - "Sounding" changes from `!slot.offline` to
      `!chain.is_block_off(layer, block)`.
    - `Makes::effect` takes a `&signal::Block`.
    - A chain that isn't flat (more layers, modules, macros, routing) is
      one `fts:signal` node with the chain as its state, as
      `tests/signal.rs` already does. It is never split into per-block
      nodes.
11. **`apps/studio/engine-assembly`**:
    - **Registry:** `effects.rs` (24) builds from a block. Until the registry
      takes blocks natively, `slot_of(block)` adapts.
    - **Graph:** `lib.rs` (46, 211, 237, 441–488, 535) keys effect nodes by
      block id (`u64` parsed). `follow(enabled, wet)` becomes
      `follow(!bypass, wet)`, and parameters come from `block.params`.
    - **Tests:** the effect, instrument and signal tests build chains through
      `EffectsAction`.
    - **Served table:** in `tests/served.rs`, drop `WAITS_ON`'s `effects` line
      and add `HEARD`'s `("effects", "effects.rs: effects_run_in_chain_order_and_moving_one_moves_it")`.
12. **Last**: delete `fx-chain`'s action and its slot-list state once nothing
    names them, keeping `SlotId`, `EffectId` and `ParamValue` where old data
    is read. Delete `signal-fx-chain`'s `fx_chains_of` once no exporter needs
    slot lists. An exporter to REAPER (`project_export`) keeps `slots_of`.

Gate for each: as WORKER.md, plus `cargo test -p studio-engine -p engine`
(the effect, instrument and signal-as-a-slot tests) and `just reference`
(plain set 7 of 7).

What follows is the original plan, kept as the record.

1. **A project-level contract for the chains.** Rename `fx-chain` to
   `effect-chains` (or keep its name). It keeps `Chain` (the owner enum,
   perhaps renamed `Owner`) and `ChainSlots`→`OwnedChain { owner, chain: signal::Chain }`.
   `FxChains` becomes `EffectChains { chains: Vec<OwnedChain> }`, with
   `from_parts` (drop owners that aren't there, repeated ids, a chain that
   fails `signal::Chain::check`), `chain(owner)`, `block(id) -> Option<(Owner, &Block)>`
   (what `slot(id)` was), `with_owners`. The action becomes
   `EffectsAction { owner, action: signal::ChainAction }`, plus
   `MoveBlockToChain { id, to_owner, to }` for the one `FxAction` that spans
   two chains (`MoveEffect { chain: Some(_) }`: `signal-fx-chain` refuses to
   map it, `MappingError::AcrossChains`). `apply` checks the owner exists,
   applies `signal::Chain::apply`, then keeps the project-wide rule a chain
   can't see: a block id is a decimal number and unique across every chain
   (`SlotExists`, now `BlockExists`). The error wraps `signal::SignalError`.
   `FxChains`' tests become this crate's, through `signal_fx_chain::chain_action`
   for the old actions. `fx_chain::{SlotId, EffectId, Slot, ParamValue}` stay
   only where old data is read.
2. **`project`** (`features/project/document/project/src/lib.rs`):
   `ProjectState::fx: FxChains` becomes `effects: EffectChains` (lines 77
   and 176). `ProjectAction::Fx(FxAction)` and `ProjectError::Fx` (751, 778,
   981) become `Effects(EffectsAction)` and `Effects(SignalError)`.
   `building_actions` (555) adds each chain with one
   `ChainAction::ReplaceChain` per owner, not one `AddEffect` per slot.
   `clearing_actions` (594) removes each block (`RemoveBlock`), or replaces
   each chain with `Chain::passthrough()`. The untagged action enum: every
   `signal` action name is new (checked against the table below), so nothing
   collides with `set_parameter` or `remove_parameter`.
3. **`loro-project`** (`EffectRecord { chain, slot }`, line 298): one record
   per block, `{ owner, block: signal::Block }` keyed by its id, so two people
   editing two effects merge. Add one record per owner for the chain's own
   fields (name, layers other than `Main` with their blocks, macros, bypass),
   or the whole `signal::Chain` as one value if per-block merging isn't
   wanted. **Reading an old document:** an `EffectRecord` with a `slot` is
   read as before and turned into a block with `signal_fx_chain::block_of`.
   Test: an old document with effects on a track, the master and an item
   opens with the same effects.
4. **`session-text`** (`write.rs`, `read.rs`, `diff.rs`): write a chain's
   blocks where slots were written. The writer takes `signal::Block` apart
   field by field with no `..`, so a new field is a compile error until it's
   written. Import produces `ChainAction`s: `diff.rs:1177`'s slot diff becomes
   a block diff. Where it built `FxAction`s, the same edits through
   `signal_fx_chain::chain_action` are the actions it wants (one text edit,
   one action).
5. **`project-conformance`**: the `FxAction` examples (lines 86–110, 274)
   become `EffectsAction`s. `chain_action` gives them one to one.
6. **The action table** (`features/control/actions/actions/src/lib.rs:617`).
   Replace the `Fx("fx", fx_chain::FxAction, …)` group with
   `Effects("effects", effect_chains::EffectsAction, …)`. Give each
   `signal::ChainAction` a line (names below; each takes `owner`), and each
   `signal::PresetAction` a line in a `Presets("presets", …)` group, which
   is applied to the user's preset library, not the project. In
   `reference/6985ad98f/coverage.tsv`, `FX_ADD` becomes
   `covered: effects.add_block`, `FX_REMOVE` `effects.remove_block`, `FX_MOVE`
   `effects.move_block`, `FX_ENABLE` `effects.bypass_block`, `FX_SET` and
   `fx_set` `effects.set_block_parameter`, `FX_STATE_SET`
   `effects.set_block_state`. The `SIGNAL_*` rows are in section 3.
   Regenerate with `UPDATE_COVERAGE=1 cargo test -p actions --test coverage`.
7. **`project-graph`** (`features/engine/graph/project-graph/src/lib.rs:94`).
   "Sounding" was `slot.enabled && !slot.offline`. It becomes
   `!chain.is_block_off(layer, block)`, which also covers a module, a mix
   phase and the whole chain switched off. Either make one node per block as
   now (`makes.effect` takes a `&signal::Block`), or one `signal-engine`
   processor per chain; the second keeps a chain's layers, sends and macros.
   A block's `wet` is mixed in `signal-dsp`'s `ChainBlock` already; a
   per-block node needs its own dry/wet.
8. **The users that only read**:
   - `mixer-view-model`: `fx_rows` and `fx_count` (170, 194, 228, 330) count
     and list `chain(owner).lanes.iter().flat_map(|l| &l.blocks)`.
   - `timeline-view-model`: lines 277 and 319, `project.fx.slot(slot)`
     becomes `project.effects.block(id)`.
   - `mix-snapshot`: its `fx: BTreeMap<SlotId, Vec<ParamValue>>` becomes a
     map by block id of `BTreeMap<String, f64>`, the block's `params`.
     Recall emits `SetBlockParameter` and `ResetBlockParameter`.
   - `track-template`: `TrackTemplate::fx: Vec<Slot>` (327, 380) becomes a
     `signal::Chain`; old templates are read through `chain_of`.
   - `rpp-to-project` (`carry.rs`): build slots as now, then `chain_of`
     (REAPER's chain is flat).
   - `plugin-host`'s docs name `fx_chain::EffectId`: unchanged, since
     `PluginId`'s text is still what a block's processor is.

**What a slot list can't say and a chain can** (`slots_of` refuses each
by name): more layers, modules, macros, routing, mix phases, keys, assets,
fallbacks, analyses, algorithms, named plain values, and a block id that isn't
a slot's number. Once the swap is made, nothing needs `slots_of` except an
exporter to a host that only has slot lists (REAPER).

## 2. `automation::Target` → `parameters::Address`

**Done on `rw/wire-remaining`** (differently in one way): `Envelope::target`
and `SetEnvelopeTarget::target` are `Address`es, saved as addresses and read
from either form; `range`, `neutral` and `track_of` are free functions of an
address. `Target` stays public, as the typed view of the addresses an
envelope may move today (`Target::from_address`) and a builder
(`From<Target> for Address`, so `Envelope::new(id, Target::Volume(t))` still
reads); `fx-chain`, `item`, `routing` and `track` stay in `automation`'s
dependencies for it. `project::has_target` takes an address (one no
`Target` names is refused); the `.session` text writes a target's tag as
before and reads `@address{…}` for any; the timeline view-model names and
scales lanes by address.

**Not made here**: every user of `automation` matches on `Target`'s
variants, and those users are other workers' files. What's done is
contained: `Target::address` and `Target::from_address`, exact both ways
for every target (`automation/src/address.rs`, with its tests). A REAPER
envelope that's none of the others (`Target::Other { track, name }`)
becomes `Address(Track(t), "other/<name>")`, so its name can never be taken
for a strip's.

### The change

In `features/project/automation/automation/src/lib.rs`:

- `Envelope::target: Target` becomes `Envelope::target: Address`. So do
  `AutomationAction::SetEnvelopeTarget { target: Address }` and
  `Automation::on(&Address)`.
- `Target::range`, `Target::neutral` and `Target::track` become free
  functions of an `Address`:
  - `range(&Address)`: a strip's volume is (0, `MAX_GAIN`); pan and width
    are (−1, 1); mute is (0, 1); pitch is (−48, 48); a `Slot`'s parameter
    is (0, 1). Anything else, an `other/…`, is unbounded.
  - `neutral(&Address)`.
  - `track(&Address)`: a `Track` holder.
- **Saved form.** `Target` writes `{"volume": 1}`, `{"parameter": {"slot": 7, "index": 3}}`;
  an `Address` writes `{"holder": {"track": 1}, "parameter": "volume"}`. Read
  both: deserialize the field through `#[serde(untagged)] enum Saved { Address(Address), Old(Target) }`
  and `Target::address()`. Keep `Target` itself for that, private.
- Drop `fx-chain`, `item`, `routing` and `track` from `automation`'s
  dependencies once nothing names their ids. That shrinks `automation`'s
  recompile count, since it stands on `parameters` alone.

### Its fallout, by file

| File | Uses | Becomes |
|---|---|---|
| `project/src/lib.rs` (49) | `Target` to find a track's envelopes when a track is removed | `automation::track(&env.target)`; a removed effect's envelopes by `Holder::Slot(id)` |
| `project/src/tests.rs` (1001) | builds envelopes on `Target::*` | `Target::*.address()` or `Address::new(…)` |
| `project-conformance/src/lib.rs` (7) | the same | the same |
| `session-text/src/{lib,write,read}.rs` | writes and reads a target's text | write the address (holder, parameter), and read the old text through `Target` |
| `session-text/src/tests.rs` | the same | the same |
| `rpp-to-project/src/carry.rs` (8), `tests.rs` | REAPER's `VOLENV2`, `PANENV2`, `PARMENV` → `Target` | → `Target::….address()` |
| `timeline-view-model/src/lib.rs` (29, 277, 319) and its tests, `timeline-view/tests/render.rs` | lane names and owner tracks by matching `Target` | match `(address.holder, address.parameter)`: the strip names in `parameters::strip` |
| `control-surface`, `mix-snapshot` | already `parameters::Address` | nothing |

## 3. The old `SIGNAL_*` ids, and what each is now

| Old id | What it did | Now |
|---|---|---|
| `SIGNAL_CHAIN` | read a track's chain (`signal.chain/1`) | a read: the `signal::Chain` value (and `signal-dsp`'s build report for each block's status) |
| `SIGNAL_BLOCK_SET`, `signal_block_set` | set a block's parameters, and its bypass | `set_block_parameter` (one per parameter), `bypass_block` |
| `SIGNAL_BYPASS` | every Signal instance on the song on or off | `bypass_chain` on each chain |
| `SIGNAL_RUN`, `signal_run` | run one of Signal's own actions | each of them is an action now: `SIGNAL_SET` is `bypass_block`, `set_block_algorithm`, `bypass_phase` or `set_phase_makeup`; `SIGNAL_BLOCK_ADD` is `add_block`; `SIGNAL_BLOCK_REMOVE` is `remove_block`; `SIGNAL_BLOCK_MOVE` is `move_block`; `SIGNAL_PRESET_LOAD` is `load_chain_preset` (or another level's) |
| `SIGNAL_KIT` | put a kit's chain on its tracks | `replace_chain` on each track's chain; making its sends is `routing`'s |
| `SIGNAL_ANALYZE` | analyse an offline block | the analysis is a render (`signal-dsp::offline`); its result lands as `set_block_analysis` |
| `SIGNAL_ANALYSIS` | read an offline block's analysis | a read: `Block::analysis` |
| (`SIGNAL_ANALYSIS_CLEAR`, `SIGNAL_ANALYSIS_STALE`, run through `SIGNAL_RUN`) | | `set_block_analysis { analysis: None }`, `mark_analysis_stale` |
| `SIGNAL_FEED`, `block_measure` | live meters and values | measurements, not actions: the processor's meters |
| `SIGNAL_SESSION` | every port of a shared session | a read: every chain whose `SignalState::instance` is a port of that session |
| `signal_block` | read one block | a read: `Layer::block` |

### Every action, by name

- **Chain** (`signal::ChainAction`):
  - blocks: `add_block`, `remove_block`, `move_block`, `replace_block`,
    `rename_block`, `bypass_block`, `set_block_unloaded`, `set_block_wet`,
    `set_block_algorithm`, `set_block_parameter`, `reset_block_parameter`,
    `set_block_state`, `set_block_key`, `set_block_asset`, `set_block_text`,
    `set_block_phase`,
    `set_block_analysis`, `mark_analysis_stale`;
  - modules: `create_module`, `set_block_module`, `ungroup_module`,
    `remove_module`, `rename_module`, `bypass_module`, `move_module`;
  - layers: `add_layer`, `remove_layer`, `rename_layer`, `move_layer`,
    `set_layer_gain`, `mute_layer`, `set_layer_notes`, `set_layer_output`,
    `add_layer_send`, `remove_layer_send`, `set_layer_trigger`;
  - phases: `bypass_phase`, `set_phase_makeup`;
  - the chain: `bypass_chain`, `rename_chain`, `replace_chain`;
  - macros: `add_macro`, `remove_macro`, `rename_macro`, `assign_macro`,
    `unassign_macro`, `set_macro`, `put_macro`, `move_macro`.
- **Presets** (`signal::PresetAction`): `save_block_preset`,
  `save_module_preset`, `save_layer_preset`, `save_chain_preset`,
  `load_block_preset`, `load_module_preset`, `load_layer_preset`,
  `load_chain_preset`, `rename_preset`, `delete_preset`.

None of these collides with a name in today's table (checked against
`features/control/actions/actions/src/lib.rs` at `740348db8`).
