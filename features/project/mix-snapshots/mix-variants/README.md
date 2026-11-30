# mix-variants

Several takes on one mix decision, auditioned while the song plays (blind if wanted), rated, loudness-matched, and the winner kept. A contract: values, `MixVariantAction` with one pure `MixVariants::apply`, and `MixReadAction::CompareMixes` (`MIX_DIFF`: a snapshot, a variant or the mix as it stands against another).

A variant is a scoped `mix_snapshot::Snapshot`. Putting one on is `mix_snapshot::recall`: ordinary mixer, routing and effect actions. `apply` returns them in an `Outcome`: `silent` runs as no undo step (an audition), `then` (a keep) is recalled after it as one undo step, so undo goes back to the mix before the audition.

From old Studio's `engine-mix/src/mix_variants.rs` at `6985ad98f`. The rules are unchanged. What changed: ids chosen by whoever adds a group or a variant (names were keys); a typed `VariantChange` (strings were resolved by name); blind `on` and `reveal` are two actions; the shuffle's seed is the caller's.

## Wiring

Not wired yet. What it needs is in `features/project/WIRING-remaining.md`, section "mix-variants":
- The state: `ProjectState.mix_variants`, kept with the song but not as undo steps.
- Reads: `read.get_project` gives `MixVariants::redacted()`.
- `.session`: a `[mix-variants]` section.
- The actions table: the `mix_variants` and `mix_read` entries.
