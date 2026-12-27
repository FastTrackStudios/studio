"""Make an excitation or pack synchronized, two-channel recordings into CAB1.

python record.py folder sweep
python record.py folder pack --models 2
Requires numpy, scipy and soundfile. See Recording.md.
"""
import argparse
from pathlib import Path
import struct

import numpy as np
import soundfile as sf
from scipy import signal


def extract(path, rate, taps):
    data, hz = sf.read(path, always_2d=True)
    if hz != rate or data.shape[1] != 2 or len(data) < rate * 6:
        raise ValueError(f"{path}: expected at least six seconds of stereo at {rate} Hz")
    if not np.isfinite(data).all() or abs(data).max() >= 1:
        raise ValueError(f"{path}: clipped or invalid samples")
    reference, mic = np.fft.rfft(data, axis=0).T
    power = abs(reference) ** 2
    if power.max() == 0 or not mic.any():
        raise ValueError(f"{path}: silent channel")
    ir = np.fft.irfft(mic * reference.conj() / (power + power.max() * 1e-8))
    peak = int(abs(ir).argmax())
    if peak + taps > 4096:
        raise ValueError(f"{path}: check reference timing")
    # Keep 32 samples before the largest excursion even for close mics.
    start = peak - 32
    aligned = np.roll(ir, -start)[:taps].copy()
    aligned[-128:] *= np.hanning(256)[128:]
    return start, aligned


def synthetic(model, depth, position, rate):
    """Damped resonances for testing the file and both microphone paths."""
    t = np.arange(2048) / rate
    bass = np.sin(2 * np.pi * (80 + 30 * model) * t) * np.exp(-450 * t)
    body = np.sin(2 * np.pi * (650 + 240 * model) * t) * np.exp(-1500 * t)
    edge = np.cos(2 * np.pi * (2400 + 650 * model) * t) * np.exp(-3800 * t)
    ir = 0.015 * (1 - depth / 4) * bass + 0.07 * body + 0.08 * (1 - 0.18 * position) * edge
    ir[0] += 0.17
    return (14 * depth + 2 * model) * rate / 48000, ir


def pack(args):
    nodes = []
    for m in range(args.models):
        for d in range(3):
            for p in range(6):
                if args.action == "demo":
                    nodes.append(synthetic(m, d, p, args.rate))
                    continue
                path = args.folder / f"m{m:02}-d{d:02}-p{p:02}.wav"
                nodes.append(extract(path, args.rate, 2048))
    first = min(start for start, _ in nodes)
    with (args.folder / "grid.cab").open("wb") as file:
        file.write(struct.pack("<4s5I", b"CAB1", args.rate, args.models, 6, 3, 2048))
        for start, ir in nodes:
            file.write(struct.pack("<f", start - first))
            file.write(ir.astype("<f4").tobytes())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("action", choices=["sweep", "pack", "demo"])
    parser.add_argument("--rate", type=int, default=48000, choices=[44100, 48000, 96000])
    parser.add_argument("--models", type=int, default=2, choices=range(1, 17))
    args = parser.parse_args()
    if args.action != "sweep":
        pack(args)
    else:
        t = np.arange(5 * args.rate) / args.rate
        sweep = signal.chirp(t, 30, 5, 20000, method="logarithmic")
        wave = np.pad(0.125 * sweep * signal.windows.tukey(len(t), 0.01), args.rate)
        sf.write(args.folder / "sweep.wav", wave, args.rate, subtype="FLOAT")
