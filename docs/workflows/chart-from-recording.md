<!-- Made from workflows/chart-from-recording/ by `UPDATE_WORKFLOWS=1 cargo test -p workflows`: edit it there. -->

# chart-from-recording

Write a song's chord chart from its recording: tempo and bars, sections, key and chords, with what isn't sure left as a question.

It can't be begun yet. It waits on:

- a read that hears the chords of each bar of a recording, with how sure it is of each

Write through the chart's own actions, never by putting a file in the song's folder: then every window follows and undo takes it back. What you can't hear for certain is a question in the chart, not a guess that looks like an answer.

The chart's language has traps. Read what `chart.set_chart_text` answers when it refuses: it names the line and the column.

Told:

- `title` (needed): The song's title, as the chart has it.
- `bars` (needed): How many bars the recording has, once they are counted.

## 1. tempo

The song's bars are the recording's bars.

With `song.tempo_from_recording`, `listen.analyze_song`, `read.get_items`.

The bars come first; a chart on wrong bars is wrong everywhere. `song.tempo_from_recording` without `bar_one` only listens: it lists where bar 1 may be, with what speaks for each. Have a person confirm the place by ear, then give its beat as `bar_one` to lay the map. Compare a bar late in the song: a drift there is a tempo that is nearly right. A bar of another length (a 2/4 before a chorus) shows as everything after it being off by the same amount.

Done when:

- the song has a recording to hear (`listen.analyze_song`, `tracks` must not be empty)

## 2. sections

The song in sections, each with its name and its bars.

With `chart.add_section`, `chart.name_section`, `marker.add_region`.

What comes back is a section. Name it as musicians do (Intro, Verse, Chorus, Bridge, Tag) and give each time its own. Count its bars; most have 4, 8 or 16, and one that doesn't is worth a second look.

Done when:

- the song has sections (`lighting.song`, `sections` must not be empty)

## 3. chords

The key, and the chords of every bar; a bar that isn't sure says so.

With `chart.set_key`, `chart.write_bars`, `chart.set_chord`, `chart.set_cue`.

The key first: it says how chords are spelled. Then the bass note of each bar, then the kind of chord. `chart.write_bars` writes several bars at once with a bar line between them. A push (a chord before its beat) belongs in the chart when the whole band plays it.

A bar you aren't sure of gets the most likely chord and a cue with a question mark (`chart.set_cue`), so that whoever reads the chart sees it.

Done when:

- the chart reads (`read.get_chart`, `` must not be empty)

## 4. leave

The chart saved with the song, its open questions listed.

With `read.get_chart`, `read.get_chart_at`, `project_file.save_session`.

`read.get_chart_at` at the start of each section answers the chord written there: check it against what you meant. Save, and list the bars with a question.

Done when:

- the song is saved (`project_file_read.list_versions`, `versions/unsaved` must be false)
