# Changing the light show live

For an agent changing the show while it plays, on the owner's request ("make the chorus red").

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

## Undo and panic

```sh
studio do history.undo --socket $S          # the last edit or script, whole
studio do light_safety.panic --socket $S     # blackout now; only light_safety.clear_panic ends it
studio do light_safety.clear_panic --socket $S
```
