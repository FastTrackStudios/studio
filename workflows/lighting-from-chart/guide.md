Name groups, roles and palettes, never fixture numbers: the show then plays on another rig. Everything here is seen without a rig. Never turn on a DMX output; say that the show is ready and leave that to a person.

## read

`lighting.song` is the sections in bars and seconds, `lighting.brief` what the chart says of each: its dynamics, its stops, who plays. `lighting.rig` lists the groups. Choose groups that neither cover nor overlap each other. `lighting.palettes` has the colours, positions and beams by name; a colour that isn't there isn't there.

## program

`lighting.start_show` makes one lighting item over the song with a lane for each group. Then one placement for each section and lane, all in one `lighting.place` (`placements`), so that it is one undo step. Two colours a section are enough. The quietest verse is not at zero, and the loudest chorus is the only thing at full. The second time a section comes, change one thing.

A group that moves needs a `position` in its look too, a focus point or a position palette by name: without one its heads stay where they rest.

## check

`lighting.check` plays the song offline and says what is dark, what flashes faster than is allowed, what has nothing programmed and which groups never light. Change what it finds and check again. Something dark on purpose (the count-in, the last bars) is declared with its reason (`lighting.declare`); don't declare what you haven't looked at. `lighting.picture` in the first bar of each section shows the stage from above.

## leave

Save the song. Report the look of each section in a line and everything you declared, with why.
