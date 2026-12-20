# Stereo EQ audit

Compared with the [published Pro-Q 4 features](https://www.fabfilter.com/products/pro-q-4-equalizer-plug-in). “Done” describes the Studio capability. The measurements below compare with analytic filters, not a null test against proprietary software.

| Feature | Before | Current result |
| --- | --- | --- |
| 24 bands, bell, shelves, cuts, notch, band-pass, tilt, flat tilt, all-pass | Present | Done |
| Steep and brickwall cuts | Present | Done through 96 dB/oct and brickwall. Continuous cuts through 36, then steps. Continuous slopes on every shape remain missing. |
| Stereo, left, right, mid, side | Present for ordinary bands | Done for spectral and solo as well |
| Zero latency, high-frequency decramping | Present | Verified for bells, shelves and cuts. Complex bell response tested in the midrange. |
| Natural phase | Missing | Done with a 4× filter bank. Delay-compensated analytic bell, shelf and cut tests. |
| Linear phase | Missing | Done at five resolutions. Symmetric impulse, exact delay and residual phase tested. |
| Nonlinear character | Base-rate processing | Done with 4× Subtle and Warm. Studio uses its own harmonic model. |
| Dynamic bell and shelf, auto/manual threshold, filtered external trigger | DSP present, engine key missing | Done in the engine API. Hosts must select the second input before building the graph. |
| Spectral dynamics | Stereo only, one region owned a bin | Independent signed ranges, placements, density, tilt, timing, auto/manual and relative triggers. Overlapping bands combine in dB. |
| Pre, post and external spectra, resolution, speed, tilt, range, freeze | Analyzer existed | Done in the native editor. The Signal panel has a smaller set of controls. |
| Masking and instance list | Compared input to output | Compare post-EQ to a key or peer by frequency. List, label and monitor peers in one process. Remote parameter editing across instances and process boundaries remains missing. |
| Solo, delta, polarity, proportional Q, auto gain, scale | Focus and delta existed | Placement-aware solo, polarity and two proportional Q laws added |
| Reset and typed values | Shared native gestures | Double-click resets. Alt-double-click opens entry. Signal uses the contract parser. |
| Sketch, Spectrum Grab, Match EQ | No connected workflow found in this folder | Basic versions. Sketch fits up to ten bells, Grab selects the strongest peak and Match fits octave differences after level normalization. These use free slots. Arbitrary peak dragging and reference-file matching remain missing. |
| Multi-select, range selection, resizing, GPU graph, peak meters | Native editor | Present. Host controls scaling and full screen. |
| Musical notes | Missing in the panel | Nearest-note snap at A4 = 440 Hz. A full piano keyboard remains missing. |
| Undo, redo, A/B and copying between instances | Missing in the panel | Local history, A/B and text transfer for bands or a preset |
| Parameter interpolation and automation | Static crossfades, block updates | Static crossfades retained. Linear edits crossfade over a partition. The DSP accepts sample-offset prepared edits. The engine controller still publishes once per block. |
| Surround and Atmos speaker selection | Missing | Missing. The processor accepts stereo. |
| MIDI Learn, Pro Tools control surfaces, interactive help, commercial plug-in formats | Outside the stereo processor | No new host integrations or formats. Studio retains its own bindings and parameter IDs. |

## Measurements

Run `cargo run --release -p eq-dsp --example phase_cost` with the host's idle-priority wrapper. Four static stereo bells, 48 kHz, 256 frames. Median time per block across 30 batches of 128 blocks after one warm-up batch. The percentage is elapsed time divided by the 5.333 ms block period. These timings exclude construction, live redesign and analyzer work.

| Phase | Samples | Delay (ms) | µs/block | Block period |
| --- | ---: | ---: | ---: | ---: |
| Zero latency | 0 | 0 | 10.65 | 0.200% |
| Natural | 37 | 0.771 | 65.50 | 1.228% |
| Linear Low | 3072 | 64.000 | 2.51 | 0.047% |
| Linear Medium | 5120 | 106.667 | 3.19 | 0.060% |
| Linear High | 9216 | 192.000 | 3.81 | 0.071% |
| Linear Very High | 17408 | 362.667 | 5.90 | 0.111% |
| Linear Maximum | 66560 | 1386.667 | 20.25 | 0.380% |

Character adds 37 samples. Active spectral processing adds 4095 samples once. Phase guarantees apply to the static bank. Dynamic filters and nonlinear processing can change phase. Linear kernels are preallocated, with the initial design made during construction. Rebuilding during automation can cost considerably more than steady-state processing.

## Signal panel

Chromium captures of the Dioxus panel rendered by `registered::panel::tests::render_signal_panel`. The comparison uses measured spectra of synthetic harmonic signals at 220 and 330 Hz. No song or external plug-in is required.

![Natural phase and per-band controls](eq-view/screenshots/natural.png)

![Linear phase and sidechain comparison](eq-view/screenshots/masking.png)
