"""Print a Saturn 2 harmonic grid from a locally installed VST3, in memory.
Use --validation for frequencies, input levels and drive outside the fit grid.
"""

import argparse
import numpy as np
import pedalboard

args = argparse.ArgumentParser()
args.add_argument("plugin")
mode = args.add_mutually_exclusive_group()
mode.add_argument("--validation", action="store_true")
mode.add_argument("--amp-midrange", action="store_true", help="measure the six additional amp profiles at 800 Hz")
options = args.parse_args()
plugin = pedalboard.load_plugin(options.plugin)
plugin.output_gain = 0.0
plugin.band_1_dynamics = 0.0
plugin.high_quality_mode = "Good"
t = np.arange(24000) / 48000
hz, drives, levels = (400, (35, 65), (0.10, 0.18)) if options.validation else (
    200, (20, 50, 80), (0.05, 0.25)
)
if options.amp_midrange:
    hz = 800
for i, style in enumerate(plugin.parameters["band_1_style"].valid_values):
    if options.amp_midrange and i not in (8, 10, 13, 14, 15, 16):
        continue
    plugin.band_1_style = style
    for drive in drives:
        plugin.band_1_drive = float(drive)
        for amplitude in levels:
            x = amplitude * np.sin(2 * np.pi * hz * t)
            y = plugin(np.array([x, x], dtype="f"), 48000, buffer_size=256)[0, -12000:]
            spectrum = np.abs(np.fft.rfft(y)) / 6000
            harmonics = spectrum[hz // 4 * np.arange(1, 9)]
            print(i, drive, amplitude, *np.round(20 * np.log10(harmonics + 1e-10), 3))
