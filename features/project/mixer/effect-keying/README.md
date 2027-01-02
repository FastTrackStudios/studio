# effect-keying

Keying an effect from another track, as the insert's "Key from" and
`effect_settings.key_from` both do it: a send from that track (before its
fader, never heard itself) onto a pair of channels past the first, and the
effect told to listen to that pair, in one step.

| | |
|---|---|
| `Keying::of(project, slot)` | an insert's key: its `sources`, and the steps `from(track)` and `off()` |
| `key_from`, `let_go` | the same by slot, for a whole effect or one band of it, with why not |
| `sends_gone`, `sources_gone`, `send_gone`, `rekeyed`, `replaced`, `loaded` | what goes with an effect, a track, a send or a preset that had to do with a key |
| `faults(project, chain)` | the keys that do nothing there: listened to and not fed, or fed and not listened to |
| `caused(project, actions)` | those that some actions would leave so |

`faults` says only what's sure: nothing about an effect that's off, or about a
hosted plug-in, which doesn't say whether it listens to its sidechain.
