# Automation by hand

Ride a fader while the song plays, see the ride, repair it where it lies.

## Ride

1. Press the mode button on a strip in the mixer or on a track's row in the arrangement, and pick **Touch**. With several tracks selected, all of them get it.
2. Play, and move the fader. A pan, a send's level and the knobs of our effects are ridden the same way.
3. Let go. In Touch the control glides back to its curve; in **Latch** it stays where it was let go of until the song stops.

The ride's lane opens under its track with the first move and is drawn as it is written. If the lanes are hidden, only the ridden ones come out; the automation button in the toolbar shows all of them. A lane out of sight is scrolled to, and a bus left out of the arrangement comes into it. One ride is one undo.

| Mode | What a move does while playing |
|---|---|
| Trim (no name on the button) | nothing is written; the fader moves the whole curve |
| Read | nothing is written; the control goes back to its curve |
| Touch | writes while held |
| Latch | writes from the first move until the song stops |
| Preview | is heard, and written only when it's punched in |
| Write | writes from play to stop, moved or not |
| Off | the curves don't play |

## Repair

1. Drag across the ruler to select the time.
2. Drag the curve inside it up or down: all of it moves, wherever on it you take hold. A point with room around it still moves alone. With Ctrl+Shift the moves get bigger or smaller.
3. A right click on the curve has the rest, under **Selected time**: louder and softer, smaller and bigger moves, Smooth, Fewer points, Straight line, Select its points.
4. **Copy selected time to** puts it at the cursor, or as far into every other section of the same name: a chorus's ride into the next chorus.

The curve outside the selected time stays as it was. One repair is one undo.

## Ride a send

With the song playing and the track on Touch, Latch or Write, drag the send's level on its strip. A level or pan picked in the sends list is written too, from there on, and so is a cell dragged in the routing matrix, from where it's let go. All three show the level that's heard: the send's own times its curve.

To ride several sends to one track, press the routing bars on a strip, then **Sends and receives**, **On the faders**, and pick a send. The faders are the sends to that track until the × on the line above the strips is pressed.

In Touch, a level picked for a send that has no curve yet sets the send itself: there is nothing to go back to after it.
