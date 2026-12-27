# One speaker, two microphones, 36 recordings

Allow 15 minutes for setup, 20 for the grid and 10 for checks. Use a quiet
room and mark one speaker, amp controls, mic axes and mounting points.
Use a clean, flat power stage. Lock the interface clock to 48 kHz. Run
`python record.py folder sweep` in this directory with an empty folder.
The seven-second float WAV has one second of silence either side of a
five-second logarithmic sweep from 30 Hz to 20 kHz at −18 dBFS peak.

Start with the amp down. Raise it gradually to a comfortable clean level.
Route the line signal to input 1 as a timing reference and the microphone
to input 2. Keep speaker outputs away from line inputs. Record the entire
file on both inputs together without processing. Aim for −12 dBFS mic peaks.
Note interface gains, amp setting, speaker and room. Keep gains fixed and
disable auto gain, gates, time stretch and normalization.

Use a cardioid dynamic (m00) then a small condenser (m01), normal to the
grille. Put each capsule 2, 12 and 22 cm from the grille (d00–02). At each
depth move from cone centre towards the rim in fifths of the radius
(p00–05). Save each stereo pair as m00-d00-p00.wav and so on. Repeat the
first point at the end for drift. Keep three extra takes at fractions
(.17,.24), (.42,.59), (.82,.86) of radius and depth range outside the grid.
Check repeats and listen to predicted minus real on these before adding nodes.

Run `python record.py folder pack --models 2`. Check the pickup has the same
dominant lobe throughout before relying on peak alignment. The tool keeps
relative gains and 2048 taps with 32 samples of lead, and stores arrival
relative to the earliest peak. Load grid.cab at the recording rate.
Keep the raw WAVs, checks, gain log and permission to distribute together.

For a synthetic check without speakers, use a separate empty folder and
run `python record.py folder demo`. From the workspace root, audition
either two-mic grid with `cargo run -p amp-sim-dsp --example movable --
folder/grid.cab input.wav output.wav` and append `--travel` for the
second pass. Use a mono 48 kHz float input, with distinct output paths.
