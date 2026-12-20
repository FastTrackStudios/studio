"""Compare aligned mono renders of the six Rescue gates at 48 kHz.

Run inside a scratch directory with N.raw (input), N.key (external keys
only), N.wet (unaligned reference) and the path to the Rust renderer.
"""

import subprocess
import sys
from pathlib import Path

import numpy as np
import soundfile as sf
from scipy.signal import butter, find_peaks, sosfilt

RATE = 48000
# RPP index, label, mode, threshold, length, debleed, external key.
TRACKS = [
    (6, "Kick In", 0, -28, 250, 25, False),
    (7, "Kick Out", 0, -28, 250, 25, True),
    (14, "Snare Top", 1, -32, 300, 25, False),
    (15, "Snare Bottom", 2, -47.97, 300, 25, True),
    (30, "Floor T1", 3, -55.8, 600, 0, False),
    (35, "Rack T2", 3, -48.87, 600, 25, False),
]


def windows(key, mode):
    # A single hit list from the unprocessed key, independent of both outputs.
    band = [(40, 140), (130, 450), (130, 450), (60, 1000)][mode]
    sos = butter(3, band, btype="bandpass", fs=RATE, output="sos")
    filtered = sosfilt(sos, key)
    levels = 10 * np.log10(np.mean(filtered.reshape(-1, 240) ** 2, axis=1) + 1e-14)
    # Most of both tom tracks is muted. Calibrate on audible edits and
    # include the rack attack above 220 Hz so low kick bleed does not set
    # the threshold. Keep only the prominent tom strikes.
    if mode == 3:
        active = key.reshape(-1, 240).any(axis=1)
        cutoff = np.percentile(levels[active], 99.9) - 10
    else:
        cutoff = np.percentile(levels, 99.9) - 18
    peaks, _ = find_peaks(levels, height=cutoff, prominence=8, distance=12)
    attack = np.zeros(len(levels), bool)
    between = np.ones(len(levels), bool)
    for peak in peaks:
        start = peak
        while start > max(peak - 5, 0) and levels[start - 1] > levels[peak] - 12:
            start -= 1
        attack[start : start + 5] = True
        between[max(start - 4, 0) : start + 30] = False
    return attack, between, len(peaks)


def energy(x):
    return np.sum(np.square(x.reshape(-1, 240), dtype="d"), axis=1)


def ratio(a, b):
    return 10 * np.log10(np.sum(a) / np.sum(b))


def score(track, exe, out):
    i, name, mode, threshold, length, debleed, keyed = track
    dry = np.memmap(f"{i}.raw", "f", "r")
    key = np.memmap(f"{i}.key", "f", "r") if keyed else dry
    ref = np.memmap(f"{i}.wet", "f", "r")
    assert len(ref) == len(dry) == len(key)
    lag = 72 if mode == 1 else 240
    frames = len(dry) - 48000
    ref = ref[lag : lag + frames]
    args = [exe, str(mode), str(threshold), "-20", str(length), str(debleed)]
    if keyed:
        args.append("key")
    if Path(f"{i}.probe").exists():
        signal = np.fromfile("probe.raw", "f")
        source = np.repeat(signal, 2) if keyed else signal
        reference = np.fromfile(f"{i}.probe", "f")[lag:]
        studio = np.frombuffer(
            subprocess.check_output(args, input=source.tobytes()), "f"
        )[: len(reference)]
        print(name, "probe residual", ratio((studio - reference) ** 2, reference**2))
    with (
        open(f"{i}.studio", "wb") as output,
        subprocess.Popen(args, stdin=subprocess.PIPE, stdout=output) as proc,
    ):
        for j in range(0, len(dry), RATE * 10):
            s = slice(j, j + RATE * 10)
            block = np.column_stack((dry[s], key[s])) if keyed else dry[s]
            proc.stdin.write(block.tobytes())
        proc.stdin.close()
        if proc.wait():
            raise RuntimeError(f"render failed for {name}")
    ours = np.memmap(f"{i}.studio", "f", "r")[:frames]
    dry = dry[:frames]
    attack, between, count = windows(key[:frames], mode)
    x, y, z = map(energy, (dry, ref, ours))
    active = between & (x > 240 * 10 ** (-8.5))
    error = energy(ours - ref)
    metrics = [ratio(x[active], v[active]) for v in (y, z)]
    metrics.extend(ratio(v[attack], x[attack]) for v in (y, z))
    metrics.extend([ratio(error[attack], y[attack]), ratio(error, y)])
    print(
        name,
        count,
        round(active.sum() * 0.005, 2),
        *(f"{m:.4f}" for m in metrics),
        flush=True,
    )
    for label, a in [("A Silencer", ref), ("B Studio", ours)]:
        sf.write(out / f"{name} - {label}.wav", a, RATE, subtype="FLOAT")


if __name__ == "__main__":
    output = Path("AB")
    output.mkdir(exist_ok=True)
    for track in TRACKS:
        if len(sys.argv) == 2 or str(track[0]) in sys.argv[2:]:
            score(track, sys.argv[1], output)
