# Editing recorded parts

Vocals, guitars, bass, keys and drum hits in the arrangement.

An edit works on the selected items. With none selected it takes what plays on the selected tracks inside the time selection, or under the edit cursor. Items in a group, and tracks in an edit group, follow. Each edit is one undo step.

## Working with tracks

Right-click a track name or hold the row on a phone. Open **Select, filter and group**. A word matches anywhere in the name. Use `*` for any number of characters and `?` for one character. **Select matches** replaces the selection. **Filter rows** narrows the arrangement in this window. Track Manager search and the mixer keep their own lists. Recalling a saved view keeps the filter. **Clear filter** reveals the rows in that view.

**Select folder children** selects all descendants. Select two or more tracks and choose **Group selected tracks** to link them. Each row shows its group numbers. **Notes, colour and icon** changes the pressed track. Choose Automatic to let the track name suggest its icon.

| Track selection in the arrangement | Result |
|---|---|
| Ctrl+Alt+Shift+D | Duplicate the selected tracks, including their clips |
| Ctrl+Alt+Shift+G | Wrap selected siblings in a folder |
| Duplicate without items in the menu | Copy the track setup and routing without clips |
| Delete with a folder selected and no clip, range or razor selection | Review the tracks and clips that would go. Keep children lifts unselected descendants and removes the selected rows and their own clips |

On a Mac use Command in place of Ctrl and Option for Alt. Each confirmed change to the song takes one Undo. Selection, filtering and cancelling a preview leave the song alone.

## Insert audio and MIDI

Choose **Insert → Audio, MIDI or image file…** (Insert in the REAPER keymap). Pick files in playback order, then choose **In sequence** or **One track each**. In sequence starts at the edit cursor and places each file after the last. One track each starts them together. The first file uses the selected track, or a new track if none is selected. For timestamped BWF prints, switch **At edit cursor** to **At recorded time**. The timestamp counts samples at the file’s own rate.

In the browser’s **Songs** source, click a file for a preview of up to 30 seconds at the current master level. MIDI notes use a simple tone. Escape stops the preview. Ctrl-click (Cmd-click on Mac) to select more files. Press Enter to insert at the edit cursor or drag to a track or an open lane. Drop below the last track to create a track. Dragging files from the desktop uses the same positions. Hold Shift for one track per file.

Session keeps copies in the song’s Media folder. Undo removes the inserted items and new tracks together. The copies remain on disk for redo. MIDI type 0 and 1 channel events follow the song tempo. The song keeps its tempo map. Use a metrical MIDI file with complete note pairs.

The MCP tool `studio.insert_media` takes `files` (absolute paths), `seconds`, optional `track` and `lane` IDs, and the switches `separate` and `recorded`. Omit the track to create one. The default start is zero.

## Keys

| Key | Does |
|---|---|
| S | split selected items at the edit cursor (click the ruler to place it) |
| Ctrl/Cmd C, X, V, D | copy, cut, paste at the cursor, duplicate |
| Shift ←/→ | nudge by the grid |
| Ctrl ←/→ | nudge 1 ms |
| Ctrl Shift ←/→ | nudge one sample |
| Ctrl Alt ←/→ | slip the sound 1 ms inside the item |
| `[` `]` | trim the start / end to the cursor |
| `(` `)` | fade in to / out from the cursor |
| F | crossfade the selected items |
| G | join pieces of one recording |
| Ctrl Delete | delete and close up |
| Shift ↑/↓ | gain ±1 dB |
| Alt M | mute or unmute selected items |
| Alt R | reverse |
| Tab, Shift Tab | to the next / previous note or word |
| E | Clean Up |

### Editing a closed folder

Click a folder item to select its recordings, including recordings in nested folders. Drag horizontally to move them on their original tracks. **Alt** copies and **Ctrl+Alt** slips the sound. Drag an edge to trim, a top corner to fade, or the overlap to move a crossfade. Select the item first to drag its gain line. At unity the line is 30% down the row.

To cut the recordings together, put the cursor at the cut and press **S**. **Ctrl**-drag makes a razor area. Drag that area to move the passage, or press **Delete** to remove it. **Ctrl+Z** undoes each edit in one step. The same commands work through MCP on the current selection. For example, call `run` with `command.change_item_gain` and `{"db":1}`. A `timeline.set_razor` area on a closed folder reaches the recordings inside it. For a custom mouse profile, bind `item.click` with your chosen modifiers to `command.mute_selected_items` or `command.delete_selected_items`.

Keep the folder closed and click **Lanes**. Each row combines one pass across the recorded tracks. Swipe across a take to use that passage in the comp. Empty routes and single-lane backing parts stay out of the swipe. A recording track with no audio there on that pass keeps what it plays, and a line at the bottom names it.

The left edge shows the take number and any rating, even halfway through a clip. Only passes with material in view take up rows. If the view scrolls during a drag, the rows stay in place until you release. The folder shares one waveform scale across the recordings so you can compare levels. This changes only the drawing.

Click the comp head to select just the visible passage as a razor area. The same take can appear elsewhere in the song. Drag the passage to move it without moving those other appearances.

With the folder selected, mark a time selection and press **T** or **Shift+T** to cycle takes. In the Session key set, **Ctrl+Shift+T** keeps the pass playing at the start of the selection. **Up** and **Down** rate only the playing take there, or at the cursor without a selection. Stars mark preferred takes and a cross marks a rejected take.

### Takes and comps

Each of these is one Undo, reaches every track in the kit's edit group (or in the closed folder), and leaves the takes themselves as they were recorded.

| To | Do |
|---|---|
| Use a passage of a take | Click **Lanes** on the track, then drag across the take. A click takes as much of it as was recorded there |
| Use a whole take, or the time selection of it | Track menu, **Promote to comp…**, then the take. **Missing on** names the tracks without it |
| Swap the take at the edit cursor | **T** or **Alt+Down** for the next, **Shift+T** or **Alt+Up** for the one before |
| Rate a take | Click a star at the right of its lane. The same star again clears it. On a phone tap the stars, then the number. With a time selection only the takes in it are rated. **Alt+1** to **Alt+5** rate the take that plays at the edit cursor on the selected tracks, **Alt+0** clears it |
| Show only the good takes | Track menu, **Show takes by stars…**, then the least number of stars. What plays stays. **Takes from** at the bottom left brings the rest back |
| Have the comp made | Track menu, **Best comp…**. Choose how much timing, pitch, level and rating count, then **Make best comp**. The button on the track goes by timing alone. The comp that played is left beside the new one, named Auto |
| See why it chose a take | Click the chip at the start of a phrase. It gives the take's marks out of 100 and the next best's. A chip goes when its takes are changed or another take is swiped over it |
| Comp one track of a kit alone | Turn off **Groups** in the bar, then swipe |
| Make the comp plain clips | **Ctrl+Alt+F** with the track selected. They go on a lane of their own and sound the same |

Tracks recorded together are matched by the pass they were recorded in, whatever their lanes are called now. Older and imported recordings are matched by the lane's name. A track that has nothing of the take keeps its own audio, and the line at the bottom says which: `Missing on Room: kept as it was`.

To try it without a recording, run `cargo test -p studio-engine --lib grouped_comp`: it makes a kit of two microphones 263 samples apart, swipes a second take in, swaps it for a third, and measures the distance at both seams. `cargo test -p timeline-view-model --lib a_comp_flattened` compares a flattened comp with the comp it was made from.

### REAPER keys

Press **?** to open the Action List. The table above describes the Session set, which stays selected until you choose **REAPER**. Your own Session bindings take priority in either set.

Choose **Import REAPER keys…**, drop a copy of `reaper-kb.ini` or `reaper-mouse.ini` or enter its path, then choose **Preview**. Review the commands and wheel gestures, conflicts and unmatched entries. **Apply** selects REAPER with the supported overrides. A conflict with a personal key keeps your key. Other conflicts replace the displayed assignment in this set. **Undo key set** swaps back in one step. This changes device settings, so Ctrl+Z still undoes song edits. The importer never runs scripts or macros and keeps the other file’s assignments when you import one file at a time.

In the REAPER set, drag an item to move it, Ctrl-drag to copy or Alt-drag to slip the recording. Your own Alt-drag copy binding still wins. Drag an edge to trim, a fade handle to shape a fade, empty space to select time, the ruler to set a loop or an envelope point to move it.

| REAPER key | In the arrangement |
|---|---|
| S, Shift+S | Split and select the right pieces, or split at the time selection or razor edges |
| G, U, Ctrl+G | Group items, ungroup, select group members |
| T, Shift+T | Switch the comp area at the edit cursor or step through takes |
| Ctrl+L, Y | Show or hide take lanes, activate the take under the pointer |
| V, P | Show or hide the volume or pan envelope |
| Shift+Up, Shift+Down | Enlarge or reduce the waveform display without changing gain |
| Z, Shift+Z | Find the next or previous zero crossing within one second |
| Ctrl+Shift+G | Glue whole selected items per track, ignoring the time selection |
| Ctrl+Delete | Cut the selected interval |
| Shift+V | Insert time and paste |
| Shift+N, Ctrl+Shift+N | Normalize peaks together or individually |
| X, Ctrl+Shift+G | Crossfade selected items or glue whole selected items |
| Left, Right | Move one pixel. Shift extends time, Ctrl steps by beat, Ctrl+Shift steps by grid |
| M, Shift+R | Add a marker or turn the time selection into a region |
| R, Ctrl+R | Toggle repeat or record |

## Playback and navigation

Choose **Page follow** to turn the page when the playhead reaches 85% of the window. **Continuous follow** keeps it in the middle once there is enough music to the left. Scroll sideways to look elsewhere. Follow resumes when the playhead reaches that page, or at the next page turn if it stayed visible. To catch up immediately, select the mode again.

| Gesture | Edit cursor | Playhead | Time selection and loop |
|---|---|---|---|
| Click the ruler to seek | Moves to the click | Seeks there | Unchanged |
| Drag a loop in the ruler | Unchanged | Unchanged | Selects the span and loops it |
| Space while stopped | Unchanged | Starts playback | Unchanged |
| Stop with Return | Unchanged | Returns to the playback start or latest seek during playback | Unchanged |
| Stop with Stay or pause with Shift+Space | Unchanged | Stays where heard | Unchanged |
| Turn repeat on with a selection | Unchanged | Unchanged | Uses the selection as the loop |
| Comma or period | Previous or next marker | No seek requested | Unchanged |
| Alt+[ or Alt+] | Previous or next region start | No seek requested | Unchanged |
| Ctrl+[ or Ctrl+] | Previous or next section start | No seek requested | Unchanged |

### Slower or faster, the pitch as it is

The dial at the title bar's right is the play rate: drag it, or double-press it for the song's own speed. On the phone it's in the track panel under Global Tracks. Pitch goes with it, as on tape, until the note beside it is pressed: from then on recordings keep their pitch at any rate, a quarter to four times. The place heard is the playhead's either way. Agents: `transport.set_play_rate`, `transport.set_play_preserve_pitch`.

This is the transport's, not saved in the song. An item's own rate and pitch are its properties, and are saved.

## Mouse

| On | Do | For |
|---|---|---|
| an item's gain line (selected items) | drag, Shift drag, double-click | gain, fine gain, back to 0 dB |
| a fade or its handle | Alt drag, Shift click | its curve, the next shape |
| an item's edge | Alt drag | stretch, pitch kept |
| a note in an item | Shift drag | pull it into time, the sound beside it stretched (its stretch markers show as lines) |
| a crossfade | drag its middle, its edge | move it, widen it |
| where two items touch | Ctrl drag | move the edit point |

Several selected items and whole groups go together. What an edit takes along with your selection (its group, a kit's other mics) is tinted and has a dashed outline; with group follow off, nothing is. Items and edges snap to the grid, their neighbours and the edit cursor by default. Hold Ctrl or Shift for a free drag.

Open the grid menu and choose **Snap to** to turn item edges, the cursor, markers and regions, razor edges, transient hits or stretch markers on or off. Choose a note value and then **Dotted** or **Swing 60%** for an uneven rhythm. Choose **Frames and samples** and a rate to nudge a selected item one frame or sample at a time with **Shift+Left** and **Shift+Right**.

To slide a single clip between two touching neighbours, right-click it and choose **Slide left one grid step** or **Slide right one grid step**. Both cuts move together. The outer edges stay fixed. Each direction appears only when the trims are possible and all three clips are unlocked and outside groups and kits.

## Tempo band

Double-click an empty spot to add a tempo point at the nearest bar. Double-click a tempo or meter to type a new value. Drag a point sideways to move it between its neighbours, or vertically to change BPM.

Right-click a point to choose a ramp to the next point or delete the point. Alt-drag vertically to bend the ramp. To set the song tempo, right-click empty space in the tempo band and press **Tap tempo** in time. Choose **Apply** to accept the reading. Tapping from a point’s menu changes that point alone.

### Tempo from the recording

Right-click or hold in the tempo band and choose **Tempo from the recording…**. Session listens to the song's drums and bass (found by their tracks' names; muted tracks and the click are left out) and makes a map with a tempo point a bar.

- **Bar 1 is at** offers the likeliest places, each with what speaks for it, such as two beats counted before it. **Hear bar 1** plays from there. The place you choose is kept as `SONGSTART`.
- The meters come from the song's chart when it has one, every change on its bar. Without a chart the beats say three or four.
- Each check says what it found, or why it says nothing about this song. A groove without the snare on 2 and 4 is judged by its kick.
- Where the chart and the recording part, such as a fade longer than the written ending, is only told. The map follows the recording and the chart keeps its ending.
- **Use this tempo** lays the map as one undo step. The recording doesn't move. Where the chart laid the song, its sections and keys go to the same bars.

An agent does the same with `song.tempo_from_recording`, and lays nothing until it's given a `bar_one`.

## Hits on the waveform

Click **Hits** on the closed Drums folder. If the button is hidden, make the row taller. Leave the panel closed. The folder shows all the pieces together. Open it to see the kick and snare separately. A click searches the playing take. **Shift-click Hits** to search all takes. The bottom bar shows progress and lets you cancel. Open **Lanes** to see the other takes’ hits in dimmer ink. Swipe a take into the comp to edit its hits on the playing row. Switching back recalls the corrections you made on that recording. The corresponding action is `edit.detect` with `all_takes: true`.

Hollow flags are unchecked detections. Solid flags are checked or placed by hand. Amber lines warn of possible bleed or an uncertain detection. A brighter line with a white flag marks quantized timing. A heavier line with an amber flag marks a hand placement. Ghost notes have half-height lines. Zoom in to separate strokes less than six pixels apart.

Click a flag to select it. To select several hits in one group, start in the top ten pixels of the row between flags and drag across them. The blue line from the ruler shows where the grabbed hit will land. The middle of the waveform stays available for item edits.

| Gesture | Result |
|---|---|
| Shift-click a flag | Approve the hit so detection keeps it |
| Drag a flag | Move the selected hits with the group’s audio, using the current snap setting |
| Ctrl-drag a flag | Correct the marker without moving audio |
| Drag the square at the foot | Stretch the audio on either side |
| Alt-click a flag | Remove the marker and leave the audio in place |
| Double-click between flags at the top of a single-piece row | Add a hit near the attack |

While hits are selected, use **Tab** and **Shift+Tab** to step forward and back. **Shift+Q** shows the grid and strength. **Q** quantizes the selected stretch. **Alt+Q** restores the recorded timing. **Backspace** clears automatic timing first. Press it again to clear hand placements. Click the waveform away from the flag strip to return to item shortcuts.

To change how strong a hit plays its drum sample, drag its flag up (stronger) or down (weaker), one step of 127 a pixel. All the selected hits go along. Double-click the flag to have it as it was played again. **Shift+Q** also has **Even**, which brings the selected hits closer to their own drum's middle strength. The recording isn't changed, only the samples.

**Edit → Drum Markers Without a Hit…** lists the markers no mic of their drum hears a stroke begin under, in the order they play, with how far off the hit is that each was probably meant for. A press on a line goes there with the marker selected. **Move to hit** puts it on that hit, **Remove** takes it out, **Keep** approves it so it isn't listed again; each is one undo. While the list is open its markers are lit on their tracks, and dragging one of their flags moves the marker alone (there's nothing heard to take with it), onto the hit near where you let go. A soft stroke, a ghost note, the second stroke of a flam and one in the ring of another are hits; so is another drum loud enough in that mic, which detection is what refuses. For an agent: `edit_read.no_hit` lists them, `edit.move_marker` moves one.

Shading marks fills and protected ranges. At the foot of an edit row, blue marks a changed rate of at least 0.85×, amber marks slower audio and red marks 0.50× or slower. Zoom in to read the rate.

### Another sample for a drum

Drums that play samples on their hits can have another sound at any time, also while the song plays. The kit's **Drum samples** panel lists each drum with the sound it has. Pick a drum to see the sounds closest to the recorded one, or the whole kit to see the other kits beside it. A press puts one in, and another press tries the next. Each is one undo step. Tracks, sends, effects and gates stay as they are. Each mic has the level the new kit's own preset gives it, lined up with the real drum, and the whole is as loud as the sound before it.

## Clean Up

A page each for **Silence**, **Breaths** (clicks and noise too), **Tighten**, **Tempo** and **Level**. It works on the selection, or on whole selected tracks. What it would do is listed as the settings change: press a line to hear it there, switch it off to leave it alone. **Put Back** takes the found gains off and closes the cuts.

Tighten follows the kick and snare's close mics, one lead part, or the grid. *Slice* cuts and moves notes (bass, guitars); *Stretch* sets stretch markers (doubled vocals). A note further than **Furthest** from what it follows is left alone: 50 ms to the drums or the grid, 80 ms to a lead part, unless you set it.

Tempo puts a recording that drifts on the song's beats. It lists the beats it hears in the selection and says how fast they were played, with the slowest and fastest stretch. **Conform** then stretches every selected track by the same amounts, so mics stay in phase, and the whole of it is one undo. If the beats come out at half or twice the speed, press **Half** or **Double**. At 50 % strength each beat goes half the way.

## The audio editor

Double-click a recorded item to open it, or a folder to open all its mics. What's done to one mic of a kit is done to every mic edited with it.

**Level** and **Draw** work on a line over the waveform: choose **Volume**, **Pan**, **Mute** or **Pitch** beside them. A volume with no points is the item's gain: drag it up or down, double-click it to put it back.

| With Level | Does |
|---|---|
| Double-click the lane | adds a point |
| Drag the line | adds a point and moves it |
| Drag a point | moves it, and the points picked with it |
| Drag across the lane | picks the points inside |
| Double-click a point | puts it back to nothing |
| Alt-click a point | takes it out |
| Shift-drag, on Volume | the gain, whatever points there are |

**Draw** writes the path you draw, with only the points it needs. **Stretch markers** pins the sound where you click and drags it into time; Alt-click takes a pin out.

**Takes** shows a track's take lanes under what it plays. Drag across one and the comp plays it there.

**Wave** and **Spectrum** choose what recordings are drawn as: the waveform, their frequencies over time (low at the bottom, brighter is louder), or both. With Spectrum on, the three numbers beside it are the lowest and highest frequency drawn and the quietest level. The corner says what's under the pointer: when, the frequency, its nearest note and how loud it was recorded there. On a phone, tap.

**Item** opens the selected item's settings. A new gain or loudness is drawn first, with the true peak and loudness it would have. If it would go over −1 dBTP, what's offered is the most gain that stays under it. Nothing changes until you press **Set**. Below it are the length, shape and curve of each fade, how the item plays, and the file it plays.

## Stretch markers

Right-click an item and choose **Stretch marker here** to pin the sound at the cursor. Nothing moves until you drag it. The marker goes on every item of the group. **Remove nearest stretch marker** and **Remove all stretch markers** are in the same menu.

An item stretches in one of four ways, chosen in the audio editor's **Item** panel:

| Stretch | For |
|---|---|
| Balanced | most things |
| Attacks | drums, picked and slapped parts: around each marker the sound plays at its recorded speed, so its attack keeps its edge |
| Sustained | pads, organs, held voices |
| Tape | pitch goes with speed, and nothing else changes in the sound |

No stretch comes back exactly. Stretched by 4 to 10 % and back again, a test of plucked notes differs from the original by this much: Tape −50 dB (sample by sample), Attacks −33 dB, Balanced −21 dB, Sustained −17 dB (those three as loudness per frequency, since keeping the pitch moves the phase). With Attacks, the first 8 ms after each marker are the recording itself to −75 dB. An item that isn't stretched is untouched in every mode.

## Macros

A macro is several actions under one name. It runs from the Action List, from a key of your own, or from an agent, and it's one undo.

- **Record:** open the Action List, choose **Macros**, then **Record**. Do the work as you always would, by key, menu or drag, then **Stop**, give it a name and **Save**. Moving the view, playing and undo aren't steps, and an edit you undo while recording is no longer one. Take a step out with its ×.
- **Run it on something else:** what you did to the selection is done to whatever is selected when it runs. A step that named one selected item or track runs on each one selected. A step that named something you hadn't selected keeps to that one. The list says which, beside each step.
- **A step that's refused** stops the macro and puts the song back as it was, and the bottom line says which step and why. An agent can save one that skips such a step instead (`"on_refusal": "skip"`).
- **Keys:** every macro is a row of the Action List, as `Macro: <name>`. Give it a key as any action.
- **With the app:** *Quantize the kit*, *Tighten the kit halfway* and *Strip silence and level*. They can't be changed or deleted. Yours are kept with this device's settings.
- **Keep in the song** writes the macro into the `macros` folder of the open song, so it goes where the song goes. **Save as a file** writes it to `macros` beside your setlists, and **Import** takes one in, dropped on the list or by its path.
- **A macro from a file is read first:** it's listed and doesn't run, by key, by an agent or by name, until you've opened **Review** and chosen **Allow**. If the file changes afterwards it asks again. Only a person in a window can allow one.
- **Parameters:** a macro can name values, each with one of its own. Wherever a step has `{"param": "strength"}`, the run's value takes its place, and a run that gives none uses the macro's own.

An agent uses `macros.list_macros`, `macros.save_macro`, `macros.delete_macro`, `macros.record_macro`, `macros.export_macro`, `macros.import_macro` and `macros.run_macro`; from a shell, `session do macros.run_macro name="Quantize the kit"`. Every macro that may run is also an action of its own name: `macro.tighten-the-kit`, with its parameters as arguments, wherever an action's name goes (a key, a control surface, a script, `studio.do`).

## For an agent

`arrange` with one of its requests does the edit; `arrange_read` with `preview_edit` and the same request says what it would do, changing nothing. Every request is in the [action reference](../api/ACTIONS.md).

## Not yet

- A stretched or trimmed edge can't be dragged on open take lanes.
- Time can't be moved on a track where a comp plays: flatten the comp first.

## Move automation with items

**Follow items** beside Ripple starts on. Click it or press Ctrl+Alt+P in the Studio keymap to toggle it. Moving or copying an item carries the track envelope points under it, including hidden lanes. The curve is pinned at the edges. A copy keeps the original ride. On another track, strip automation lands on an existing envelope for the same parameter. Effects and sends stay on their own tracks. Undo restores the item and the automation together.

Turn **Follow items** off to leave track automation in place during moves, copies, ripple edits and section moves. The song remembers the choice. An item's own envelopes always travel with it. The corresponding control action is `automation.set_automation_follows_items` with `on` set to true or false.

## Copy a ride onto another control

Hold **Ctrl+Alt** and drag across an envelope lane to select all its points between two times. Drag a selected point to move the group, or press Delete to remove it. The media stays in place.

Right-click empty space in a different lane where the first point should land. **Copy points here** keeps matching values. **Fit points here** maps a different continuous control across the destination range. Check the new level before playing, since the top of a pan sweep can become maximum gain. Undo removes the copy in one step.

## Draw a ride

**Ctrl-drag** from open space in an envelope lane to draw a ride. Drag back over a section to redraw it. With Snap on, the pencil fills the grid lines you cross. With Snap off, it removes redundant points while preserving bends. Release to keep the stroke in one undo step, or press Escape to cancel.

**Ctrl+Shift-drag** on empty space draws a straight line. On the curve between two points, the same gesture raises or lowers both ends. On a selected group or a selected stretch of curve it still scales the ride. **Ctrl-drag** from an existing point to lock the drag to its first direction. Start vertically to keep the timing or horizontally to keep the value.
