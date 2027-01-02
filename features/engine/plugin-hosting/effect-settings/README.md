# effect-settings

An effect's settings, set by name and in the units its window shows, several
in one step:

```json
{"action": "set_effect_settings", "slot": 12,
 "settings": {"on_1": true, "type_1": "low shelf", "gain_1": -3, "q_1": 0.7}}
```

`key_from` keys an effect, or one band of it, from another track, and
`release_key` lets it go; `effect-keying` is their rule.

`settle` is the rule: what each one named is held as, or why it isn't taken
(no such setting, out of its range, not one of its choices). It reads the
effect's own list (`parameters::Parameter`), the one its window, its processor
and `plugin_query.list_effect_parameters` read.

What is **held**, saved and played is a plain value, which is not always the
number shown: a percent's 35 is held as 0.35, and the EQ's Q as 1.414 times
the Q it is. `effects.set_block_parameter` sets the held value; this sets the
shown one. Neither moves what a saved song holds.
