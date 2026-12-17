# The MIDI editor, gesture by gesture

One clip per gesture, made by `UPDATE_CLIPS=1 cargo test -p midi-editor-view --lib tests::interactions` from `apps/showcase/midi-editor.styx`: real pointer and modifier events through the editor on the `midi` fixture, the held keys in the key badge. *Not yet* is a gesture the editor can't do yet (the run says why).

36 of 36 gestures done.

| clip | gesture | binding | |
|---|---|---|---|
| ![draw a note](studio/draw-a-note.gif) | draw a note | alt+drag on empty roll | done |
| ![insert a note](studio/insert-a-note.gif) | insert a note | double-click empty roll | done |
| ![select a note](studio/select-a-note.gif) | select a note | click a note | done |
| ![add a note to the selection](studio/add-a-note-to-the-selection.gif) | add a note to the selection | shift+click a note | done |
| ![toggle a note in the selection](studio/toggle-a-note-in-the-selection.gif) | toggle a note in the selection | ctrl+click a note | done |
| ![marquee selection](studio/marquee-selection.gif) | marquee selection | drag on empty roll (shift: added) | done |
| ![select none](studio/select-none.gif) | select none | click empty roll, or Escape | done |
| ![select a row](studio/select-a-row.gif) | select a row | click a key | done |
| ![select every note](studio/select-every-note.gif) | select every note | ctrl+A | done |
| ![select notes like this one](studio/select-notes-like-this-one.gif) | select notes like this one | shift+double-click a note | done |
| ![invert the selection](studio/invert-the-selection.gif) | invert the selection | ctrl+I | done |
| ![move notes](studio/move-notes.gif) | move notes | drag a note | done |
| ![move notes off the grid](studio/move-notes-off-the-grid.gif) | move notes off the grid | shift+drag a note | done |
| ![copy notes](studio/copy-notes.gif) | copy notes | alt+drag or ctrl+drag a note | done |
| ![resize a note's start](studio/resize-a-note-s-start.gif) | resize a note's start | drag a note's left edge | done |
| ![resize a note's end](studio/resize-a-note-s-end.gif) | resize a note's end | drag a note's right edge | done |
| ![erase a note](studio/erase-a-note.gif) | erase a note | double-click a note | done |
| ![delete notes](studio/delete-notes.gif) | delete notes | Delete | done |
| ![duplicate notes](studio/duplicate-notes.gif) | duplicate notes | ctrl+D | done |
| ![transpose notes](studio/transpose-notes.gif) | transpose notes | ↑ ↓ (shift: an octave) | done |
| ![nudge notes](studio/nudge-notes.gif) | nudge notes | ← → | done |
| ![quantize notes](studio/quantize-notes.gif) | quantize notes | Q | done |
| ![mute notes](studio/mute-notes.gif) | mute notes | M | done |
| ![write notes with sharps](studio/write-notes-with-sharps.gif) | write notes with sharps | # | done |
| ![write notes with flats](studio/write-notes-with-flats.gif) | write notes with flats | B | done |
| ![let the rule spell notes](studio/let-the-rule-spell-notes.gif) | let the rule spell notes | N | done |
| ![set a velocity](studio/set-a-velocity.gif) | set a velocity | drag a stem in the velocity lane | done |
| ![add a controller point](studio/add-a-controller-point.gif) | add a controller point | click a controller lane | done |
| ![move a controller point](studio/move-a-controller-point.gif) | move a controller point | drag a point | done |
| ![remove a controller point](studio/remove-a-controller-point.gif) | remove a controller point | double-click a point | done |
| ![zoom across](studio/zoom-across.gif) | zoom across | ctrl+wheel | done |
| ![zoom the rows](studio/zoom-the-rows.gif) | zoom the rows | alt+wheel | done |
| ![scroll the rows](studio/scroll-the-rows.gif) | scroll the rows | wheel | done |
| ![scroll across](studio/scroll-across.gif) | scroll across | shift+wheel | done |
| ![change the grid](studio/change-the-grid.gif) | change the grid | click a division | done |
| ![snap on and off](studio/snap-on-and-off.gif) | snap on and off | the snap button | done |
