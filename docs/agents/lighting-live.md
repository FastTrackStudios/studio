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

## Undo and panic

```sh
studio do history.undo --socket $S          # the last edit or script, whole
studio do light_safety.panic --socket $S     # blackout now; only light_safety.clear_panic ends it
studio do light_safety.clear_panic --socket $S
```
