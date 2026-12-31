<!-- Made from workflows/comp-takes/ by `UPDATE_WORKFLOWS=1 cargo test -p workflows`: edit it there. -->

# comp-takes

Comp a track's takes, or a kit's: the best take of every phrase, seams where they are heard least, the takes left as they are.

A comp chooses between lanes; it never cuts, moves or removes a take. Every take stays on its lane, a click away. What an analysis answers is a proposal: `comp_analysis.*` changes nothing, the comping actions it answers do.

Timing and hits are measured. Which take has the feeling is not: where two takes are close, say so and leave the choice to a person.

Told:

- `group` (needed): The track whose lanes hold the takes, or the folder of a group comped as one, by id.
- `stretches` (needed): The phrases or sections to choose for: [{start, end}] in seconds.
- `phrase_bars` (`4`): How many bars a phrase is, where one take is kept.

## 1. survey

Know every take, phrase by phrase, before choosing any.

With `comp_analysis.rank_takes`, `read.get_items`.

`comp_analysis.rank_takes` with the stretches: each take's score there, best first, and what it played. Look at how far apart the first two are. Leave out a take that is `unplayable` there (it has no audio over all of the stretch). One that is `undetected` was not judged, which doesn't make it bad. `kept` stretches were chosen by a person: they stay.

Done when:

- every phrase has takes to choose from (`comp_analysis.rank_takes`, `stretches/*/takes` must not be empty)

## 2. choose

The best take of each phrase plays, in a comp of its own beside the one that was there.

With `comp_analysis.propose_best_comp`, `comping.add_comp_area`, `comping.set_active_comp`, `comping.audition_lane`.

`comp_analysis.propose_best_comp` with `auto: true` answers actions that make a new comp, a copy of the one that plays, with the best take in every phrase that needs another. Send its `actions` in the order they came, as one undo step. Whoever comped before you still has their comp.

A whole phrase from one take sounds like a performance. Don't choose bar by bar because the scores let you.

Done when:

- no phrase has a better take that isn't playing (`comp_analysis.propose_best_comp`, `choices` must be empty)

## 3. seams

Every change of take is cut where it is heard least.

With `comp_analysis.survey_seams`, `comp_analysis.trim_seam`, `comping.move_comp_area_edge`, `comping.set_comp_area_fades`, `listen.listen`.

`comp_analysis.survey_seams` lists each change of take, how much it is heard where it is, and where it would be heard least; `moves` says whether that is worth it. Its `actions` move the edges that are; send them and survey again, until none moves. `comp_analysis.trim_seam` answers actions too: they end the old take just before a downbeat, so that it sounds once. Never put a seam inside a held note. Listen to the bar on each side of every seam.

With one take throughout there are no seams: leave the step out and say so.

Done when:

- no seam would be heard less somewhere else (`comp_analysis.survey_seams`, `seams/*/moves` must be false)

## 4. leave

The takes not chosen still there, the song saved.

With `project_file.save_session`.

Save the song. Report which take plays in which phrase, the phrases where the choice was close, and the seams a person should listen to.

Done when:

- the song is saved (`project_file_read.list_versions`, `versions/unsaved` must be false)
