# Lighting, gesture by gesture

One clip per gesture, made by `just interactions` from `apps/showcase/lighting-interactions.styx`: real pointer and key events through the view, the held keys in the key badge. *Not yet* is a gesture the view can't do yet (the run says why); *no clip* is one the view lists with no clip written.

9 of 12 gestures done.

| clip | gesture | binding | |
|---|---|---|---|
| ![move a lighting item](studio/move-a-lighting-item.gif) | move a lighting item  | drag it in the arrangement | done |
| ![trim a lighting item](studio/trim-a-lighting-item.gif) | trim a lighting item  | drag its edge | done |
| ![split a lighting item](studio/split-a-lighting-item.gif) | split a lighting item  | s at the edit cursor, the item selected | done |
| ![copy a lighting item](studio/copy-a-lighting-item.gif) | copy a lighting item  | alt+drag it | done |
| ![a cue's colour](studio/a-cue-s-colour.gif) | a cue's colour  | a swatch, its clip picked | done |
| ![a clip's level](studio/a-clip-s-level.gif) | a clip's level  | level up or down | done |
| ![a clip's fades](studio/a-clip-s-fades.gif) | a clip's fades  | fade in or out, longer or shorter | done |
| ![a clip's speed](studio/a-clip-s-speed.gif) | a clip's speed  | slower or faster | done |
| ![a cue placed at the playhead](studio/a-cue-placed-at-the-playhead.gif) | a cue placed at the playhead  | press a cue under Place | done |
|  | a chase's rate  | not yet: a chase is an effect of the show's profile, and a project's show can't carry its profile (`show::ShowAction::SetLibrary`, asked for in `features/lighting/WIRING.md` §1, isn't wired), so no chase plays to change | no clip (the view's gestures) |
|  | a palette  | not yet: no show action changes a palette (palettes are the profile's, carried by the same unwired `SetLibrary`) | no clip (the view's gestures) |
|  | the cue list by hand (GO)  | not yet: the show's cue-list player (`show-engine`) isn't in the engine; a song's lights are its lighting items | no clip (the view's gestures) |
