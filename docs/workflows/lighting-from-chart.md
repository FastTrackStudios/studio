<!-- Made from workflows/lighting-from-chart/ by `UPDATE_WORKFLOWS=1 cargo test -p workflows`: edit it there. -->

# lighting-from-chart

Make a song's light show from its sections: a look for each, checked section by section with no rig and no light output.

Name groups, roles and palettes, never fixture numbers: the show then plays on another rig. Everything here is seen without a rig. Never turn on a DMX output; say that the show is ready and leave that to a person.

Told:

- `sections` (needed): Each section and its look: [{section, nth, colour, level}], the colours by their palettes' names.
- `groups` (needed): The groups of the rig that carry the show, by name.
- `aims` (`{}`): Where each group that moves points: {group: a focus point or a position palette, by name}.

## 1. read

Know the song's sections and the rig's groups, and light only what is there.

With `lighting.song`, `lighting.brief`, `lighting.rig`, `lighting.palettes`.

`lighting.song` is the sections in bars and seconds, `lighting.brief` what the chart says of each: its dynamics, its stops, who plays. `lighting.rig` lists the groups. Choose groups that neither cover nor overlap each other. `lighting.palettes` has the colours, positions and beams by name; a colour that isn't there isn't there.

Done when:

- the song has sections (`lighting.song`, `sections` must not be empty)
- the rig has groups (`lighting.rig`, `groups` must not be empty)

## 2. program

Every section has a look, its level following the song's dynamics.

With `lighting.start_show`, `lighting.place`, `lighting.change`, `lighting.shows`.

`lighting.start_show` makes one lighting item over the song with a lane for each group. Then one placement for each section and lane, all in one `lighting.place` (`placements`), so that it is one undo step. Two colours a section are enough. The quietest verse is not at zero, and the loudest chorus is the only thing at full. The second time a section comes, change one thing.

A group that moves needs a `position` in its look too, a focus point or a position palette by name: without one its heads stay where they rest.

Done when:

- the show has lighting items (`lighting.shows`, `items/*/clips` must not be empty)

## 3. check

Nothing dark, flashing or unlit that isn't meant.

With `lighting.check`, `lighting.picture`, `lighting.declare`, `lighting.change`.

`lighting.check` plays the song offline and says what is dark, what flashes faster than is allowed, what has nothing programmed and which groups never light. Change what it finds and check again. Something dark on purpose (the count-in, the last bars) is declared with its reason (`lighting.declare`); don't declare what you haven't looked at. `lighting.picture` in the first bar of each section shows the stage from above.

Done when:

- nothing is found that wasn't declared as meant (`lighting.check`, `findings` must be empty)

## 4. leave

The show saved with the song. Turning on light output is a person's to do.

With `project_file.save_session`.

Save the song. Report the look of each section in a line and everything you declared, with why.

Done when:

- the song is saved (`project_file_read.list_versions`, `versions/unsaved` must be false)
