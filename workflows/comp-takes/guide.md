A comp chooses between lanes; it never cuts, moves or removes a take. Every take stays on its lane, a click away. What an analysis answers is a proposal: `comp_analysis.*` changes nothing, the comping actions it answers do.

Timing and hits are measured. Which take has the feeling is not: where two takes are close, say so and leave the choice to a person.

## survey

`comp_analysis.rank_takes` with the stretches: each take's score there, best first, and what it played. Look at how far apart the first two are. Leave out a take that is `unplayable` there (it has no audio over all of the stretch). One that is `undetected` was not judged, which doesn't make it bad. `kept` stretches were chosen by a person: they stay.

## choose

`comp_analysis.propose_best_comp` with `auto: true` answers actions that make a new comp, a copy of the one that plays, with the best take in every phrase that needs another. Send its `actions` in the order they came, as one undo step. Whoever comped before you still has their comp.

A whole phrase from one take sounds like a performance. Don't choose bar by bar because the scores let you.

## seams

`comp_analysis.survey_seams` lists each change of take, how much it is heard where it is, and where it would be heard least; `moves` says whether that is worth it. Its `actions` move the edges that are; send them and survey again, until none moves. `comp_analysis.trim_seam` answers actions too: they end the old take just before a downbeat, so that it sounds once. Never put a seam inside a held note. Listen to the bar on each side of every seam.

With one take throughout there are no seams: leave the step out and say so.

## leave

Save the song. Report which take plays in which phrase, the phrases where the choice was close, and the seams a person should listen to.
