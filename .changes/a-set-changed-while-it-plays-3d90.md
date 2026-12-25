---
"studio" = "patch"
"studio-engine" = "patch"
"studio-web" = "patch"
"set-performance" = "patch"
"setlist" = "patch"
"transport" = "patch"
"metronome" = "patch"
"media-store" = "patch"
"follower" = "patch"
"show-follow" = "patch"
"midi-sync" = "patch"
"midi-ports" = "patch"
"signal-assembly" = "patch"
"surface-host" = "patch"
---

A set changed while it plays, and the click, hold up on stage.

- The setlist deleted, or its folder gone, while it plays: the set plays on through its songs.
- A song put in the place of the one playing is the next one, and a song added to the open set is made ready like the others.
- A key changed for the song playing is taken once it stops.
- The same song twice in two keys: the first keeps its key to its last beat.
- The click no longer stutters at 90, 105 or 110 % speed, and a jump to a section has its first beat.
- Following Live into a song that isn't here is silence, not the song before. Play pressed while Live plays doesn't make it jump, and Stop while recording stops it too.
- Loop pressed as a song ends doesn't loop the next one.
- Session opens when another app holds its port, or when the latest session doesn't; Ignition when its last set is gone.
- In a browser, Next pressed twice quickly ends on the right song.
- A section pressed on another device as the song changes isn't played in the next song. Back and Forward in a song's last moment leave the next song to come in at its start.
- A stop pressed while the next song opens stays a stop, and a song chosen right after a jump plays.
- A tempo set by hand ends with its song.
- Timecode started again after a pause plays from there, and timecode ahead of the song waits at its start.
- Opening another setlist lets go of the memory the one before used.
- A note held on a synth outside ends when its song does, or when its track is sent to another port or channel.
- Gear led by MIDI clock is on the beat after a start or a jump from anywhere, goes round a loop with the song, and goes on when its cable is put back.
