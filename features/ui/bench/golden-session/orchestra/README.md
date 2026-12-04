# The orchestra session: Ode to Joy as a full score

The golden session's orchestra on its own: the Orchestra folder (Woodwinds,
Brass, Percussion, Harp, Strings; 17 instrument tracks in score order, their
placeholder instruments and the golden template's colours) with the **Ode to
Joy** excerpt laid on it from the timeline's start. It is the project the
score item style is judged on: zoomed in, the lanes read top to bottom as a
full score.

- **The music**: Beethoven's theme from his Ninth Symphony (1824), public
  domain everywhere; the orchestration is ours (`../fixture/scores/ode-to-joy.py`
  wrote `../fixture/scores/ode-to-joy.musicxml`). 24 bars at 120 in 4/4, D
  major then F major, every instrument playing but the harp (its track is
  there, tacet; Going Home is the score with a harp): slurs, eighth-note triplets,
  staccato, tenuto, accents, marcato, fermatas, timpani rolls, `p`/`mf`/`ff`,
  hairpins, Violin 2 divisi, the horns in two voices, clarinet, trumpet and
  horns written transposed.
- **The items**: each track's notes in items 8 bars long (three a track),
  the notes at concert pitch with their spelling and notation, as in the
  golden session.
- **Not here**: the Fanfare (its meter changes) and Going Home stay in the
  golden session only.

| File | What it is |
|---|---|
| `orchestra.session` | the session text |

## Opening it

```sh
just studio-orchestra
```

(a fresh copy in `target/golden-open/orchestra`, so the committed file is
never written). No audio: the instruments are the built-in synth.

## Rebuilding it

`just golden` writes it after the golden session, from the committed Ode
alone (`rebuild/orchestra_session.rs`, the same code that lays the Ode in the
golden session); it needs no source, so it is written even where the golden
source isn't. `golden-session`'s `the_committed_orchestra_is_what_the_ode_makes_today`
checks the committed file against a fresh build on every machine.
