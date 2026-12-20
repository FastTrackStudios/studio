# De-esser audio checks

The listening comparison uses 12 seconds of an isolated lead vocal from
90 to 102 seconds of the separated stem. The mono 24-bit source fed both
channels at its original level, 48 kHz. The rest of the mix chain was out
of circuit. On Voyager, Pedalboard 0.9.26 hosted the macOS Pro-DS VST3 in
512-frame blocks. Studio ran the same Rust DSP compiled to WebAssembly in
Node. Both started from reset and outputs were latency compensated. The
correlation peak was at zero samples for both. The native release example on
Battleship reproduced all 1,152,000 float samples of the Studio render exactly.

The VST3 component state from the project reported Allround, Split Band,
−50 dB threshold, 6 dB range, 5500–14000 Hz detection, 12 ms lookahead,
100% link, internal key, no oversampling, and +1.83 dB output. The saved
Mid link preference is inactive at 100% stereo link. Studio uses the
detector's lower edge for its separately adjustable split. The mono source
does not exercise the difference between linked stereo and mid-only.

Both listening files retain the output trim. For the numbers below, remove
1.83 dB from each wet output, then calculate reduction as
`20 log10(dry RMS / wet RMS)` per non-overlapping 20 ms window.
Full-band windows require dry RMS above −50 dBFS. For the detection band,
use a Hann window, sum squared FFT magnitudes from bins 110 through 280
inclusive, and divide the square root by 416. Keep windows above −65 dBFS
in that band. Errors compare the two reductions in each retained window.

| Measurement | Windows | Mean Pro-DS GR | Mean Studio GR | Mean absolute error | P95 absolute error |
|---|---:|---:|---:|---:|---:|
| Full band | 477 | 0.354 dB | 0.125 dB | 0.239 dB | 0.547 dB |
| 5.5–14 kHz | 435 | 1.204 dB | 1.163 dB | 0.534 dB | 1.009 dB |

Across the whole passage, the RMS reduction was 0.363 dB for Pro-DS
and 0.090 dB for Studio. The split and detector responses differ. This
measures audible level changes. Single Vocal
uses relative band energy, periodicity and energy above the speech band.
It can still mistake other noisy sources for consonants.

For the native equivalent, run
`cargo run --release -p deesser-dsp --example measure -- dry.f32 studio.f32`
with interleaved stereo 48 kHz little-endian floats. The example flushes
and trims 576 samples. Without file arguments it times the five processing
options. Run `cargo test -p deesser-dsp -p deesser-engine` for the synthetic
fricatives, metallic decay, reconstruction, delay, routing and allocation tests.
