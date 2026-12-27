# Bass Enhancer

Black-box comparison with Bass XXL 1.3. Only audio I/O and exposed controls were used to fit the model. No reference audio or presets ship here.

With harmonics at zero, measure impulses and seeded noise at each slope with boost off and on. The dry path has unity magnitude but three all-pass rotations, twice at focus and once at the upper edge. Subtract dry to isolate the return. Its magnitude and phase give a low pass into a high pass at focus followed by a low pass at the upper edge. Each is a doubled Butterworth of order 1, 2 or 4. Order 1 reverses polarity before shaping. Upper edge in Hz is focus times two raised to the octave range. Boost is the settled amplitude relative to full scale (+36 dB), sampled in percentage steps.

The nonlinear path is an approximation. For a root signal x, use a linear and full-wave term, plus three pairs of one-pole memories a and b tracking x and |x| at 80, 240 and 720 Hz. The eleven terms per pair are listed in Shape::rectify. Solve for their weights after the return filters by least squares at eleven drive values. Training signals were modulated multitones across four roots plus complex sine partials from 30 to 200 Hz weighted towards 60 Hz. Interpolate between rows. Oversampling evaluates the shaper twice with a linear midpoint and averages the pair. No compressor or lookahead.

## Checks

At 44.1/48/96 kHz the settled linear path at 12 dB/octave nulled below −140 dB on noise and tone bursts. At 48 kHz all slopes nulled below −130 dB. The saved 60.293396 Hz, 90% harmonics, 67% boost, one octave, 12 dB/octave setting gave −50.69 dB on a held-out six-second mono sum of three bass excerpts. The largest octave error was 0.15 dB. Compare RMS of the difference to reference RMS, no gain correction, no shift, one second of silence first. The test pins our own 60 Hz partials at 0.25 peak.

Ten held-out factory programs ranged from −60.03 to −36.99 dB. The approximation misses the 0.2 dB band goal in some programs, particularly the quiet top octave with oversampling, and below 40 Hz at high boost. A fixed sample delay omits the reference's settling glide. Startup, moving controls and oversampling are not exact matches.
