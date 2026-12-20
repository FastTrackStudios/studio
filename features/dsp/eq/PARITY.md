# Studio EQ audit

Compared with the [published Pro-Q 4 features](https://www.fabfilter.com/products/pro-q-4-equalizer-plug-in). “Done” describes the Studio capability. The phase tests use analytic filters. Four isolated renders provide direct comparisons with Pro-Q 4.

| Feature | Before | Current result |
| --- | --- | --- |
| REAPER insert replacement | Hosted plug-in state only | Opt-in Studio EQ import for supported VST2, VST3 and CLAP states. See the comparison below. |
| 24 bands, bell, shelves, cuts, notch, band-pass, tilt, flat tilt, all-pass | Present | Done |
| Continuous slopes | Cut ladder through 36 dB/oct, then steps | Studio cuts interpolate through 96 dB/oct with a separate brickwall setting. Bounded shapes interpolate adjacent cascades. The legacy raw preset setter retains stepped upper cuts. Experimental Shelf Alt and unstable Band Shelf designs still have validation limits. |
| Stereo, left, right, mid, side | Present for ordinary bands | Done for spectral and solo as well |
| Zero latency, high-frequency decramping | Present | Verified for bells, shelves and cuts. Complex bell response tested in the midrange. |
| Natural phase | Missing | Done with a 4× filter bank. Delay-compensated analytic bell, shelf and cut tests. |
| Linear phase | Missing | Done at five resolutions. Symmetric impulse, exact delay and residual phase tested. |
| Nonlinear character | Base-rate processing | Done with 4× Subtle and Warm. Studio uses its own harmonic model. |
| Dynamic bell and shelf, auto/manual threshold, filtered external trigger | DSP present, engine key missing | Desktop inserts accept a stereo key through the graph’s key input. |
| Spectral dynamics | Stereo only, one region owned a bin | Independent signed ranges, placements, density, tilt, timing, auto/manual and relative triggers. Overlapping bands combine in dB. |
| Pre, post and external spectra, resolution, speed, tilt, range, freeze | Analyzer existed | Done in the native editor. The Signal panel has a smaller set of controls. |
| Masking and instance list | Compared input to output | Compare post-EQ to a key or peer by frequency. Monitor, label and edit another engine instance in the same process. Peer edits affect live state. They do not write another track’s preset or cross process boundaries. |
| Solo, delta, polarity, proportional Q, auto gain, scale | Focus and delta existed | Placement-aware solo, polarity and two proportional Q laws added |
| Reset and typed values | Shared native gestures | Double-click resets. Alt-double-click opens entry. Signal uses the contract parser. |
| Sketch | Missing from Signal | Draw boosts and cuts, fit bell frequencies, gains and widths against the residual curve, and drag individual nodes. Uses disabled slots. |
| Spectrum Grab | Missing from Signal | Freeze the spectrum, select among up to 24 separated local peaks and drag vertically to create a bell. |
| Match EQ | Missing from Signal | Compare live, captured or WAV reference power on a log grid. Normalize broadband level and choose correction strength and up to 24 bands. Capture averages 100 display frames. WAV imports up to 256 MiB and eight channels. |
| Multi-select, range selection, resizing, GPU graph, peak meters | Native editor | Present. Host controls scaling and full screen. |
| Musical notes | Missing in the panel | Click the frequency-aligned keyboard or snap a band to the nearest note at A4 = 440 Hz. |
| Undo, redo, A/B and copying between instances | Missing in the panel | Local history, A/B and text transfer for bands or a preset |
| Parameter interpolation and automation | Static crossfades, block updates | Studio effect lanes, scheduled edits and learned CC events are applied at sample offsets. Monitor shows the processed frame and actual delay. Latency changes still require graph compensation. Filter settling, STFT hops and FIR partition crossfades still apply. |
| Surround and immersive speaker selection | Missing | The engine supports 5.1, 7.1, 7.1.4 and 9.1.6 PCM with per-band speaker masks. A host must construct a matching bus. Studio’s standard insert is stereo. Atmos object metadata and rendering remain outside the EQ. |
| MIDI Learn and help | Missing | The desktop graph copies controller messages to the EQ alongside the instrument. The instance editor learns and clears channel-specific CC mappings. Help covers the graph and capture workflows. Mappings last for the instance lifetime. |
| Pro Tools control surfaces and commercial plug-in formats | Missing | No new commercial formats or proprietary hardware integration. |

## Replacing Pro-Q 4 on import

Launch the desktop engine with `FTS_IMPORT_STUDIO_EQ=1` and open the REAPER project. The setting affects every REAPER import in that process. Leave it unset for ordinary imports. Save the resulting Studio project separately. The importer only reads the source.

The importer recognizes VST3, CLAP and VST2 by plug-in identity and decodes FFBS version 1 with 576 or 600 parameters. It preserves band positions, placement, slopes, output trim, phase, character, dynamics, spectral controls and supported external detector routes. The source's normalized output-level envelope maps to Studio's output gain. The import report identifies each replacement, unmapped external detectors and any insert kept because the state, routing or automation needs review. Parallel inserts, unsupported parameter envelopes and unrecognized layouts require review. Existing REAPER import limits still apply, including container routing and wet/dry settings.

The `rpp-to-project` example `audit_eq` takes a project path and optionally a stereo float WAV. It compares ordinary and converted project actions, checks the resulting insert order, bypass, other processors and output envelope points, and can feed every EQ the same audio independently. With a single EQ and a third path for a matching reference WAV it reports the latency-compensated residual. The `studio_eq_project` example reads REAPER text on stdin and emits Studio JSON on stdout after checking the saved effects and automation. Pass `--original` to export the same project with hosted inserts.

| Read-only check | Result |
| --- | --- |
| Multitrack project | 49 of 49 inserts translated, 140 enabled bands, 40 dynamic including one spectral, five output automation points. All three external detectors have a key. Two had explicit routing. The third uses the only active stereo receive on channels 3/4. Ambiguous or absent receives remain flagged. |
| Earlier project version | 33 of 33 translated, 77 enabled bands |
| Two flat CLAP reference renders | Exact cancellation |
| VST3 low cut | −151.96 dB residual relative to reference RMS |
| CLAP narrow band-pass with auto gain | −133.33 dB residual relative to reference RMS |

The isolated comparisons used three seconds of identical stereo noise at 48 kHz and pre-existing REAPER renders. They exposed an initial dry fade and an auto-gain error on narrow pass bands. Loaded stages now start engaged and a second-order narrow pass uses its equivalent noise bandwidth for makeup gain. The latter is an approximation. These checks do not establish a whole-mix null or cover all dynamic, spectral, nonlinear and phase settings.

The initial stability run processed 44,554,080 frames per insert with finite output. After the startup and auto-gain fixes, all 49 inserts ran on the same 30-second excerpt. Its input already peaked at +1.48 dBFS. The highest individual output was +6.05 dBFS. This stress test feeds a dry stereo mix to every processor and detector independently. It does not simulate the gain staging or sidechain sources of the original tracks.

## Measurements

Run `cargo run --release -p eq-dsp --example phase_cost` with the host's idle-priority wrapper. Four static stereo bells, 48 kHz, 256 frames. Median time per block across 30 batches of 128 blocks after one warm-up batch. The percentage is elapsed time divided by the 5.333 ms block period. These timings exclude construction, live redesign and analyzer work.

| Phase | Samples | Delay (ms) | µs/block | Block period |
| --- | ---: | ---: | ---: | ---: |
| Zero latency | 0 | 0 | 11.89 | 0.223% |
| Natural | 37 | 0.771 | 71.26 | 1.336% |
| Linear Low | 3072 | 64.000 | 2.45 | 0.046% |
| Linear Medium | 5120 | 106.667 | 2.90 | 0.054% |
| Linear High | 9216 | 192.000 | 3.84 | 0.072% |
| Linear Very High | 17408 | 362.667 | 5.96 | 0.112% |
| Linear Maximum | 66560 | 1386.667 | 18.52 | 0.347% |

Character adds 37 samples. Active spectral processing adds 4095 samples once. Phase guarantees apply to the static bank. Dynamic filters and nonlinear processing can change phase. Linear kernels are preallocated, with the initial design made during construction. Rebuilding during automation can cost considerably more than steady-state processing.

## Using the Signal panel

Select **Monitor** to choose an EQ. **Compare** selects its sidechain or another EQ. The blue trace is the monitored output and the orange trace is the reference. Red marks overlapping energy. **Grab peaks** freezes the display. Drag a blue peak vertically to place a bell. **Match EQ** can use that display, a four-second capture or a read-only WAV. Use **Apply match** to write the fitted bells to the open panel. A disabled band can contain old settings, so save a preset before reusing those slots.

**Edit instance / MIDI** targets the monitored EQ directly. Choose a target and press **Learn CC**, then move the hardware control. The same panel exposes speaker buttons when the engine provides an immersive layout. Meters, remote controls and live comparison require an in-process analyzer.

## Signal panel

Chromium captures of the Dioxus panel rendered by `registered::panel::tests::render_signal_panel`. The comparison uses measured spectra of synthetic harmonic signals at 220 and 330 Hz. No song or external plug-in is required.

![Natural phase and per-band controls](eq-view/screenshots/natural.png)

![Linear phase and sidechain comparison](eq-view/screenshots/masking.png)
