Write through the chart's own actions, never by putting a file in the song's folder: then every window follows and undo takes it back. What you can't hear for certain is a question in the chart, not a guess that looks like an answer.

The chart's language has traps. Read what `chart.set_chart_text` answers when it refuses: it names the line and the column.

## tempo

The bars come first; a chart on wrong bars is wrong everywhere. `song.tempo_from_recording` without `bar_one` only listens: it lists where bar 1 may be, with what speaks for each. Have a person confirm the place by ear, then give its beat as `bar_one` to lay the map. Compare a bar late in the song: a drift there is a tempo that is nearly right. A bar of another length (a 2/4 before a chorus) shows as everything after it being off by the same amount.

## sections

What comes back is a section. Name it as musicians do (Intro, Verse, Chorus, Bridge, Tag) and give each time its own. Count its bars; most have 4, 8 or 16, and one that doesn't is worth a second look.

## chords

The key first: it says how chords are spelled. Then the bass note of each bar, then the kind of chord. `chart.write_bars` writes several bars at once with a bar line between them. A push (a chord before its beat) belongs in the chart when the whole band plays it.

A bar you aren't sure of gets the most likely chord and a cue with a question mark (`chart.set_cue`), so that whoever reads the chart sees it.

## leave

`read.get_chart_at` at the start of each section answers the chord written there: check it against what you meant. Save, and list the bars with a question.
