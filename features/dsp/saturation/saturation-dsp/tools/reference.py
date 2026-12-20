"""Measure an installed Saturn 2 VST3 in memory. No session or files are opened for writing.
Run with uv run --with numpy --with pedalboard reference.py /path/to/Saturn.vst3
"""

import sys
import numpy as np
import pedalboard as pb

p = pb.load_plugin(sys.argv[1])


def setv(name, v):
    p.parameters[name].raw_value = v


def run(x):
    y = p(np.array([x, x], dtype="f"), 48000, buffer_size=256)
    return np.std(y[:, -24000:], axis=1)


t = np.arange(48000) / 48000
for k, v in [("output_gain", 0.5), ("band_1_drive", 0), ("band_1_dynamics", 0.5)]:
    setv(k, v)
for key in ["band_1_pan", "band_1_drive_pan", "input_pan", "output_pan"]:
    for val in [0.25, 0.75, 1.0]:
        setv(key, val)
        print(key, val, getattr(p, key), run(0.05 * np.sin(2 * np.pi * 1000 * t)))
    setv(key, 0.5)
freq = [40, 80, 160, 320, 640, 1250, 2500, 5000, 10000, 16000]


def levels():
    return 20 * np.log10([run(0.01 * np.sin(2 * np.pi * f * t))[0] for f in freq])


ref = levels()
for key in ["band_1_bass", "band_1_mid", "band_1_treble", "band_1_presence"]:
    setv(key, 1.0)
    print(key, getattr(p, key), np.round(levels() - ref, 1))
    setv(key, 0.5)
for d in [0.5, 0.25, 0.0, 0.75, 1.0]:
    setv("band_1_dynamics", d)
    print(
        "dyn",
        d,
        np.round(
            [
                20
                * np.log10(
                    run(10 ** (db / 20) * np.sin(2 * np.pi * 1000 * t))[0] + 1e-10
                )
                - db
                + 3.01
                for db in [-60, -48, -36, -24, -12, -6]
            ],
            2,
        ),
    )
p = pb.load_plugin(sys.argv[1])

N = 8192
n = np.arange(N)
w = (
    0.35875
    - 0.48829 * np.cos(2 * np.pi * n / (N - 1))
    + 0.14128 * np.cos(4 * np.pi * n / (N - 1))
    - 0.01168 * np.cos(6 * np.pi * n / (N - 1))
)
p.output_gain = 0.0
p.band_1_dynamics = 0.0
p.band_1_drive = 85.0
for style in ["Warm Tube", "Screaming Amp", "Destroy"]:
    p.band_1_style = style
    for hq in ["Off", "Good", "Superb"]:
        p.high_quality_mode = hq
        results = []
        for f in [3500, 5500, 8000, 10500, 13500]:
            k = round(f * N / 48000)
            x = 0.85 * np.sin(2 * np.pi * k * np.arange(4 * N) / N)
            y = p(np.array([x, x], dtype="f"), 48000, buffer_size=256)[0, -N:]
            power = np.abs(np.fft.rfft(w * y)) ** 2
            idx = np.arange(len(power))
            mask = (idx >= 8) & (idx < int(20000 * N / 48000))
            for j in range(k, len(power), k):
                mask &= abs(idx - j) > 4
            results.append(
                10 * np.log10(power[mask].sum() / power[k - 4 : k + 5].sum())
            )
        print(style, hq, np.round(results, 2), np.mean(results).round(2))

p.high_quality_mode = "Off"
for style in p.parameters["band_1_style"].valid_values:
    p.band_1_style = style
    for drive in [0.0, 50.0, 85.0]:
        p.band_1_drive = drive
        x = 0.25 * np.sin(2 * np.pi * 170 * np.arange(4 * N) / N)
        y = p(np.array([x, x], dtype="f"), 48000, buffer_size=256)[0, -N:]
        spectrum = np.abs(np.fft.rfft(y * w))
        print(
            style,
            drive,
            "RMS dB",
            round(float(20 * np.log10(np.std(y))), 2),
            "H2..H6 dBc",
            np.round(
                20 * np.log10(spectrum[340:1021:170] / max(spectrum[170], 1e-12)), 2
            ),
        )
