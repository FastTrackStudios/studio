# The MIDI editor, gesture by gesture

One clip per gesture, made by `UPDATE_CLIPS=1 cargo test -p midi-editor-view --test interactions` from `apps/showcase/midi-editor.styx`: real pointer and modifier events through the editor on the `midi` fixture, the held keys in the key badge. *Not yet* is a gesture the editor can't do yet (the run says why).

34 of 34 gestures done.

| clip | gesture | binding | |
|---|---|---|---|
| ![draw a note](studio/draw-a-note.gif) | draw a note [ableton](ableton/draw-a-note.gif) [pro-tools](pro-tools/draw-a-note.gif) | alt+drag on empty roll | done |
| ![insert a note](studio/insert-a-note.gif) | insert a note [ableton](ableton/insert-a-note.gif) [pro-tools](pro-tools/insert-a-note.gif) | double-click empty roll | done |
| ![select a note](studio/select-a-note.gif) | select a note [ableton](ableton/select-a-note.gif) [pro-tools](pro-tools/select-a-note.gif) | click a note | done |
| ![add a note to the selection](studio/add-a-note-to-the-selection.gif) | add a note to the selection [ableton](ableton/add-a-note-to-the-selection.gif) [pro-tools](pro-tools/add-a-note-to-the-selection.gif) | shift+click a note | done |
| ![toggle a note in the selection](studio/toggle-a-note-in-the-selection.gif) | toggle a note in the selection [ableton](ableton/toggle-a-note-in-the-selection.gif) [pro-tools](pro-tools/toggle-a-note-in-the-selection.gif) | ctrl+click a note | done |
| ![marquee selection](studio/marquee-selection.gif) | marquee selection [ableton](ableton/marquee-selection.gif) [pro-tools](pro-tools/marquee-selection.gif) | drag on empty roll (shift: added) | done |
| ![select none](studio/select-none.gif) | select none [ableton](ableton/select-none.gif) [pro-tools](pro-tools/select-none.gif) | click empty roll, or Escape | done |
| ![select a row](studio/select-a-row.gif) | select a row [ableton](ableton/select-a-row.gif) [pro-tools](pro-tools/select-a-row.gif) | click a key | done |
| ![select every note](studio/select-every-note.gif) | select every note [ableton](ableton/select-every-note.gif) [pro-tools](pro-tools/select-every-note.gif) | ctrl+A | done |
| ![move notes](studio/move-notes.gif) | move notes [ableton](ableton/move-notes.gif) [pro-tools](pro-tools/move-notes.gif) | drag a note | done |
| ![move notes off the grid](studio/move-notes-off-the-grid.gif) | move notes off the grid [ableton](ableton/move-notes-off-the-grid.gif) [pro-tools](pro-tools/move-notes-off-the-grid.gif) | shift+drag a note | done |
| ![copy notes](studio/copy-notes.gif) | copy notes [ableton](ableton/copy-notes.gif) [pro-tools](pro-tools/copy-notes.gif) | alt+drag or ctrl+drag a note | done |
| ![resize a note's start](studio/resize-a-note-s-start.gif) | resize a note's start [ableton](ableton/resize-a-note-s-start.gif) [pro-tools](pro-tools/resize-a-note-s-start.gif) | drag a note's left edge | done |
| ![resize a note's end](studio/resize-a-note-s-end.gif) | resize a note's end [ableton](ableton/resize-a-note-s-end.gif) [pro-tools](pro-tools/resize-a-note-s-end.gif) | drag a note's right edge | done |
| ![erase a note](studio/erase-a-note.gif) | erase a note [ableton](ableton/erase-a-note.gif) [pro-tools](pro-tools/erase-a-note.gif) | double-click a note | done |
| ![delete notes](studio/delete-notes.gif) | delete notes [ableton](ableton/delete-notes.gif) [pro-tools](pro-tools/delete-notes.gif) | Delete | done |
| ![duplicate notes](studio/duplicate-notes.gif) | duplicate notes [ableton](ableton/duplicate-notes.gif) [pro-tools](pro-tools/duplicate-notes.gif) | ctrl+D | done |
| ![transpose notes](studio/transpose-notes.gif) | transpose notes [ableton](ableton/transpose-notes.gif) [pro-tools](pro-tools/transpose-notes.gif) | ↑ ↓ (shift: an octave) | done |
| ![nudge notes](studio/nudge-notes.gif) | nudge notes [ableton](ableton/nudge-notes.gif) [pro-tools](pro-tools/nudge-notes.gif) | ← → | done |
| ![quantize notes](studio/quantize-notes.gif) | quantize notes [ableton](ableton/quantize-notes.gif) [pro-tools](pro-tools/quantize-notes.gif) | Q | done |
| ![mute notes](studio/mute-notes.gif) | mute notes [ableton](ableton/mute-notes.gif) [pro-tools](pro-tools/mute-notes.gif) | M | done |
| ![write notes with sharps](studio/write-notes-with-sharps.gif) | write notes with sharps [ableton](ableton/write-notes-with-sharps.gif) [pro-tools](pro-tools/write-notes-with-sharps.gif) | # | done |
| ![write notes with flats](studio/write-notes-with-flats.gif) | write notes with flats [ableton](ableton/write-notes-with-flats.gif) [pro-tools](pro-tools/write-notes-with-flats.gif) | B | done |
| ![let the rule spell notes](studio/let-the-rule-spell-notes.gif) | let the rule spell notes [ableton](ableton/let-the-rule-spell-notes.gif) [pro-tools](pro-tools/let-the-rule-spell-notes.gif) | N | done |
| ![set a velocity](studio/set-a-velocity.gif) | set a velocity [ableton](ableton/set-a-velocity.gif) [pro-tools](pro-tools/set-a-velocity.gif) | drag a stem in the velocity lane | done |
| ![add a controller point](studio/add-a-controller-point.gif) | add a controller point [ableton](ableton/add-a-controller-point.gif) [pro-tools](pro-tools/add-a-controller-point.gif) | click a controller lane | done |
| ![move a controller point](studio/move-a-controller-point.gif) | move a controller point [ableton](ableton/move-a-controller-point.gif) [pro-tools](pro-tools/move-a-controller-point.gif) | drag a point | done |
| ![remove a controller point](studio/remove-a-controller-point.gif) | remove a controller point [ableton](ableton/remove-a-controller-point.gif) [pro-tools](pro-tools/remove-a-controller-point.gif) | double-click a point | done |
| ![zoom across](studio/zoom-across.gif) | zoom across [ableton](ableton/zoom-across.gif) [pro-tools](pro-tools/zoom-across.gif) | ctrl+wheel | done |
| ![zoom the rows](studio/zoom-the-rows.gif) | zoom the rows [ableton](ableton/zoom-the-rows.gif) [pro-tools](pro-tools/zoom-the-rows.gif) | alt+wheel | done |
| ![scroll the rows](studio/scroll-the-rows.gif) | scroll the rows [ableton](ableton/scroll-the-rows.gif) [pro-tools](pro-tools/scroll-the-rows.gif) | wheel | done |
| ![scroll across](studio/scroll-across.gif) | scroll across [ableton](ableton/scroll-across.gif) [pro-tools](pro-tools/scroll-across.gif) | shift+wheel | done |
| ![change the grid](studio/change-the-grid.gif) | change the grid [ableton](ableton/change-the-grid.gif) [pro-tools](pro-tools/change-the-grid.gif) | click a division | done |
| ![snap on and off](studio/snap-on-and-off.gif) | snap on and off [ableton](ableton/snap-on-and-off.gif) [pro-tools](pro-tools/snap-on-and-off.gif) | the snap button | done |
