# Changing the light show live

For an agent changing the show while it plays, on the owner's request ("make the chorus red").

**Programming a show, or reaching for a look, colour preset or effect: start at
[`docs/ignition/`](../ignition/README.md).** It is the guide to the Ignition
library (looks, colour presets with role slots, tagged effects, plans and
intent cues), its workflow, and [the generated reference](../ignition/REFERENCE.md).
Target roles, never fixtures or group names; when something is missing, add it
to the library rather than making a one-off. This page is the command runbook.

**Always pass `--socket`.** Without it, `studio do` goes to the newest Studio running, and that may be a scratch one. Find the live socket with `ls /run/user/1000/fts-studio/control-*.sock` (the number is the pid).

```sh
S=/run/user/1000/fts-studio/control-<pid>.sock
studio do <action> k=v --json '{…}' --socket $S     # exit 0 done, 2 refused (JSON says why), 3 no Studio
```

## What an action takes

```sh
studio do read.find_actions query=lighting --socket $S        # names, effect, one line each
studio do read.describe_action name=lighting.change --socket $S  # its argument JSON Schema
```

In MCP, the `actions` and `describe` tools do the same.

## The current song's show

```sh
studio do read.get_set_performance --socket $S                       # which song is playing
studio do lighting.song --socket $S                                  # sections in seconds, bars, beats
studio do lighting.show_of_song --socket $S                          # per section: what each track plays
studio do lighting.show_of_song section=Chorus nth=2 --socket $S     # narrowed (and track=Movers, hits=true)
```

Each row of `show_of_song` gives a track (Movers, Wash, Back…), its `item`, `lane` and `clips`, the `target`, and `plays`: usually a library **scene** resolved to its `colour`, `level`, `position`, `beam` and `effects`. `own: true` means the clip carries its own palettes because it has been changed.

## The five common edits

Each is one undo step and takes effect on the next frame. A changed clip gets palettes of its own, so the library scene, and every other section that uses it, stays as it was.

```sh
# 1. Colour: the chorus of this song red (every chorus: repeat with nth=2, 3, or use a script)
studio do lighting.change section=Chorus colour=Red --socket $S
# 2. Kill the strobe in the bridge (effect clips named *strobe* are muted; strobe effects in scenes are removed)
studio do lighting.change section=Bridge remove_effects=strobe --socket $S
# 3. Movers to the drummer for the intro (a focus point by name: lighting.rig lists them)
studio do lighting.change section=Intro track=Movers position=Drummer --socket $S
# 4. Level: the wash down to 40% in verse 2
studio do lighting.change section="Verse 2" track=Wash level=0.4 --socket $S
# 5. Mute a track's lanes over a span (and unmute it with lane_muted=false)
studio do lighting.change --json '{"at":{"bars":[33,40]},"track":"Hits 1","lane_muted":true}' --socket $S
```

You can also give `at` as `{"section":"Chorus","nth":2}`, `{"bars":[a,b]}` or `{"seconds":[a,b]}`. Narrow it with `track`, `item`, `lane`, `clips` and `kind` (scene, look, effect, press), and pass `hits:false` to leave the Hits tracks alone. Effect parameters: `params={"speed":2}`, with `effect=<name>` to touch only that effect. `add_effects` and `effects` (a full replacement) take names or `{effect, params, bars}`. Colour, position and beam names come from `studio do lighting.palettes --socket $S`.

Adding a new look over a span, on a lane of its own: `lighting.add_lane` then `lighting.place` (see `features/control/agents/lighting-lens/SKILL.md`).

To check without the rig: `studio do lighting.picture bar=45 --socket $S` (each fixture's colour and level), or `studio do lights_read.frame --socket $S` (what the rig is getting now).

## Analysing a song

Read what the song already knows before listening to anything: one call
gives it, and it's kept beside the song, so each song is analysed once.

```sh
studio do listen.analyze_song --socket $S                         # the whole song: session first, then summaries
studio do listen.analyze_song section=chorus --socket $S          # + curves over the choruses
studio do listen.analyze_song track=kick per_beat=2 --socket $S   # + one track's curves in half beats
studio do listen.analyze_setlist --socket $S                      # every song of the set playing, ahead (a job)
studio do jobs.list_jobs --socket $S                              # its progress, in songs
```

- **`session` comes first, read not computed:** `hits.pieces` per kit piece
  (each `[beats, bar, beat in bar, strength, seconds]`, from the hit items),
  `sections` (regions, with their beats), `markers` (the band's notes:
  "drums out", "stop") and `cues`. Place drum lights on these hits; don't
  detect them again.
- **Then what it computed** from each track's own files (where each item
  plays, its offset, rate, stretch markers and fades; before effects and
  faders): `tracks` (mean and peak dBFS, hits, how much it plays),
  `sections` (each track's mean and peak, the section's `energy_db`,
  `hits_per_beat`), and with a filter `curves`: `energy_db` and
  `brightness_hz` per beat (or half), `hits` as `[beat, strength]`, and
  `at_s`, the second each value starts at.
- The first call on a song takes about a second; after that it's read from
  `<song folder>/<song>.analysis.json` (`cached: true`). An edit to the
  items, tempo or tracks makes it stale and it's read again; `fresh=true`
  forces it.
- `listen.measure_sections` is each section's level, loud or not, and
  vocal or not from the tracks named as voices; `measured` and `sung_from`
  say which tracks.
- Don't use `listen.listen` to find the song's shape: it renders through
  the effects (now about 15x real time for a 10 s span, 30x for a whole
  song) and is for how one point sounds.

## Saving

Edits live in the open song until it's saved:

```sh
studio do project_file.save_session --socket $S
```

## Another song, not the open one

Every action, script and save can run on a song other than the open one. The song open in Studio stays open, and so do its windows, the transport and an outside player Studio follows (Ableton). Name the song by its setlist entry's title, its entry's id, or its session folder:

```sh
studio do lighting.change section=Chorus colour=Red song="She's American" --socket $S
studio do item.set_rate id=362 rate=1 song="She's American" --socket $S
studio do history.undo song="She's American" --socket $S           # that song's own undo
studio do project_file.save_session song="She's American" --socket $S
studio script "/tmp/warp-pitch/She's American.luau" --song "She's American" --socket $S   # one undo step, on that song
```

`song=` is the target unless the action has a `song` field of its own; `--song` is always the target. In MCP, `studio.use_song {song}` points every later call at that song, and `{song: null}` points them back at the open one. In Luau, `script.run`'s `song` runs the whole script on that song, as one undo step there. `with_song("She's American", function() … end)` runs part of a script on another song; each of those calls is its own undo step on that song.

Only the song's **document** is loaded: its tracks, items (positions, rates, stretch markers), markers, tempo and lighting, plus its own history and files. No audio is loaded. If the setlist already made the song ready for gapless, the edit goes to that copy, so going to the song plays it. Otherwise its document is read now and kept in the same place. Either way there is one copy, and a song edited this way is never read from disk again until Studio restarts. Edits stay in that copy until you save it (`project_file.save_session song=…`).

Renders and `listen.*` work too (`studio do listen.render_mix --json '{"request":{}}' song=…`). They load what the render needs then, off the audio thread: an offline copy of the engine built from that song's document, with its media found from its own folder and its plug-ins from its own project. Nothing plays live. What needs the live engine (the transport, a live tap, recording, `edit.*` worked out against media) is refused with the reason; open the song to run those.

## Luau

One script is one undo step. If it fails, the whole run is taken back.

```lua
-- every chorus red on the movers, the strobe out of the bridge
local song = lighting.song{}
local n = 0
for _, s in ipairs(song.sections) do
  if s.name == "Chorus" then
    n += 1
    lighting.change{section = "Chorus", nth = n, track = "Movers", colour = "Red"}
  end
end
pcall(lighting.change, {section = "Bridge", remove_effects = "strobe"})  -- fine if there's none
return n
```

```sh
studio script choruses.luau --socket $S            # or: studio script - < file, --args '{…}'
studio do script.run --json '{"source":"return lighting.show_of_song{section=\"Intro\"}"}' --socket $S
```

Inside a script, every module is a table (`lighting.change{…}`, `read.get_transport{}`). `call("name", {…})` reaches any op, and `describe("name")`, `ops()` and `print` are available too. A refusal raises a table (`class`, `message`, `see`) that `pcall` catches. In MCP, the `script` tool runs the same thing.

## Make a new effect

Before making one, look in [the reference](../ignition/REFERENCE.md): the
library may have it. If it doesn't and the effect is worth keeping, it belongs
in the factory library ([promoting an item](../ignition/README.md#promoting-an-item)),
with its `kind`, `weight` and `tags`, not only in the user folder.

An effect is a Luau file in the user's library, `<studio data>/lighting/effects` (on Linux `~/.local/share/studio/lighting/effects`), over the shipped ones. It plays from the next frame wherever a clip names it, and an edit to the file plays without a restart (files edited by hand are seen within a few seconds). A file that doesn't load is refused with its line and the version playing stays. These are files, not the song: no undo step.

```lua
-- the wash breathing on every bar, a little deeper than "breathe"
return {
  family = "intensity",
  about = "the wash breathing on every bar",
  recipe = {
    steps = {
      { apply = { { Dimmer = 1 } },   ease = "Sine", transition = 1, width = 1 },
      { apply = { { Dimmer = 0.3 } }, ease = "Sine", transition = 1, width = 1 },
    },
    target = { Role = "Wash" },
    timing = { direction = "Forward", measure = 4, once = false, phase_offset_deg = 0, phase_spread_deg = 0, speed = { Master = "Song" } },
  },
}
```

```sh
studio do effect_library.create_effect_file name="bar breathe" --json "$(jq -n --rawfile s bar-breathe.luau '{source: $s}')" --socket $S
studio do effect_library.update_effect_file name="bar breathe" --json "$(jq -n --rawfile s bar-breathe.luau '{source: $s}')" --socket $S
studio do effect_library.list_effect_files --socket $S        # every effect, with its last load error
studio do effect_library.read_effect_file name=breathe --socket $S   # a shipped one's source, to start from
```

A name is lower-case words and digits with single spaces (`bar breathe` is the file `bar-breathe.luau`); `read_effect_file` on a shipped effect shows the other shapes (`phaser`, `frame`, `params`). MAtricks presets are the same with `*_matricks_preset` and `return { matricks = { … } }`.

### What a `frame` effect is given: `ctx`

A `frame = function(ctx, fixture, p)` effect runs every frame for every
fixture. `ctx` is the clock and the song around now, worked out when the
song was loaded (never per frame):

| Field | What it is |
|---|---|
| `ctx.secs`, `ctx.beats` | since the clip started |
| `ctx.beat_phase`, `ctx.bar_phase` | how far through the beat and the bar, 0 to 1 |
| `ctx.tempo` | beats a minute |
| `ctx.hits.<piece>` | each kit piece's hits around now (`kick`, `snare`, `hat`, `tom`, `crash`, …): `level` (the last hit's strength falling to 0 over a beat: decay from it), `since` (beats since the last; `math.huge` before the first), `at` (where the last is, in the song's beats: the same while it rings, so pick by it), `strength` (the last's, 0 to 1), `next` (beats to the next; `math.huge` after the last), `next_strength`. Absent when the song has none of that piece |
| `ctx.section` | the section playing (a region), or `nil` between them: `name` (`"Chorus 2"`), `index` (from 1), `phase` (0 to 1 through it), `beats` (since it began), `length` (beats) |
| `ctx.audio` | `level`, `low`, `mid`, `high`: 0 to 1 against their own loudest in the song, smoothed between half beats (`low` is the tracks below 300 Hz that half beat, `high` above 3 kHz); `tracks.<name>` each track's own |

The hits come from the session's hit items (the drum-hits items, and drum
markers an older import left); a piece the session has no hits of comes
from the song's analysis (`<song>.analysis.json`, `listen.analyze_song`),
by its track's name (`Kick In` is `kick`; another track is its name in
lower case). `ctx.audio` is from that analysis too: a song never analysed,
or edited since, has levels of 0. Run `listen.analyze_song` once and the
next frames hear it.

```lua
-- the front wash hit on every kick, red through the choruses
return {
  family = "intensity",
  about = "the wash on the kick, red in the chorus",
  frame = function(ctx, fixture, p)
    local kick = ctx.hits.kick
    local chorus = ctx.section and ctx.section.name:find("Chorus")
    return {
      Dimmer = kick and kick.level or 0,
      ["ColorAdd.Red"] = chorus and 1 or 0.3 * ctx.audio.level,
    }
  end,
}
```

## Rehearsal: reference mode and Ableton

At rehearsal Studio plays each song's **reference** alone (the stems aren't loaded) while Ableton runs on another computer, and the owner switches between following Ableton, controlling it, and their own session.

```sh
studio --setlist <id> --reference                 # start in reference mode; `reference true` in studio.styx (or STUDIO_REFERENCE=1) always does
studio do perform.hear by=reference --socket $S    # reference mode on: each song's reference alone, saved with the setlist
studio do perform.hear by=stems --socket $S        # off: every song as its session says (no session was changed)
studio do read.get_set_performance --socket $S     # "hearing": "reference" | "stems"
```

The reference is a track named `Reference`, a track tagged `+G:REFERENCE`, or anything in a `Reference` folder; it plays even where the session mutes it. It's a playback session: no effect or plug-in is loaded on any track, input, item or the master (the saved chains are untouched and come back when it's off), and everything else that sounds (stems, guide, click, MIDI) is left out; the session's own mutes are never changed; lights, video, markers, sections and analysis read the session as it is. A song with no reference plays as its session says. Songs still roll into each other on the sample.

Follow, Remote and Detached are one switch (the mode selector, top right). Give the ports once; after that every switch is the mode alone:

```sh
studio do transport_link.set_link_mode mode=remote port=<osc port> host=<ableton host> remote_port=<its command port> --socket $S   # first time
studio do transport_link.set_link_mode mode=follow --socket $S     # follow Ableton (Studio doesn't drive it)
studio do transport_link.set_link_mode mode=remote --socket $S     # follow and control it: play, stop and seek go to Ableton
studio do transport_link.set_link_mode mode=detached --socket $S   # Studio's own transport; Ableton left alone, the link kept
studio do read.get_following --socket $S                           # role, detached, lock, where Ableton is
```

Going back to follow or remote from detached jumps to where Ableton is. Refusals: `nothing_followed` (no port given yet: pass `port=`), `no_remote` (pass `host=` and `remote_port=`).

## Undo and panic

```sh
studio do history.undo --socket $S          # the last edit or script, whole
studio do light_safety.panic --socket $S     # blackout now; only light_safety.clear_panic ends it
studio do light_safety.clear_panic --socket $S
```
