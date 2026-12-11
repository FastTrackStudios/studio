# comping-dsp

The engine-side rules of comping a group (a kit) from its takes, as pure functions:
- `phrases`: where its phrases are.
- `clear_seam` and `clear_of_hits`: where a seam goes so it never cuts through a hit.
- `stay_or_leave`: whether a phrase leaves the main take.
- `seams` and `allowed`: a comp's seams and how far each may move.
- `moves`: whether moving a seam is worth it.

`quantize-dsp` does the judging (`comp::rank`, `comp::step`, `seam::best`). What these functions choose is done with ordinary `comping` actions. The `comp_analysis` reads (`comping::CompAnalysisAction`) are answered with both.

Ported from old Studio's `engine-edit/src/{comp_song,seams}.rs` at `6985ad98f`. The rules and their numbers are unchanged; the project reads they were tangled with stay with the engine. Old Studio had no tests for these functions; the tests here are new.

## Wiring

None: a library. The engine calls it when it answers `comp_analysis`.
