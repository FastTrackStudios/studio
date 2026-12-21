"""What one plug-in family adds to the mix, in REAPER and in Session, side by side.

    uv run --with numpy python3 -I docs/session/coco-mix/contrib.py \\
        REAPER_FULL.wav REAPER_OFF.wav SESSION_ALL.wav SESSION_WITHOUT.wav \\
        --a-at 30.5 --from 600 --seconds 60

REAPER's contribution is its full render less its render with the family
offline (`renders/voyager/off/`); Session's, its render with every stand-in
less its render without that family's. Each Session render is lined up on
REAPER's full one by itself (a stand-in with latency moves the graph's).
Prints each contribution's level against the mix, their octave bands, and
how alike they are (the residual of one against the other, and their
correlation): a gate, a clipper or a saturator can match sample for sample,
a different reverb only in level and colour.
"""

import argparse
import pathlib
import sys

import numpy as np

# Beside it (run with -I, its own folder isn't on the path).
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from compare import db, lag_of, read, rms  # noqa: E402


def main():
    parser = argparse.ArgumentParser()
    for name in ("reaper_full", "reaper_off", "session_all", "session_without"):
        parser.add_argument(name)
    parser.add_argument("--a-at", type=float, default=30.5, help="the song's time at REAPER's renders' first sample")
    parser.add_argument("--from", dest="start", type=float, default=600.0, help="where the stretch starts, in the song")
    parser.add_argument("--seconds", type=float, default=60.0)
    parser.add_argument("--b-at", type=float, default=None, help="the song's time at Session's renders' first sample (default: --from)")
    parser.add_argument("--reach", type=float, default=0.5)
    args = parser.parse_args()
    (full, rate), (off, _) = read(args.reaper_full), read(args.reaper_off)
    begin = int((args.start - args.a_at) * rate)
    frames = int(args.seconds * rate)
    full, off = full[begin:begin + frames], off[begin:begin + frames]
    b_at = args.start if args.b_at is None else args.b_at

    def lined_up(path):
        samples, _ = read(path)
        samples = samples[int((args.start - b_at) * rate):]
        probe = min(len(samples), len(full), 20 * rate)
        lag = lag_of(full[:probe].mean(axis=1), samples[:probe].mean(axis=1), rate, args.reach)
        samples = samples[lag:] if lag > 0 else np.concatenate([np.zeros((-lag, samples.shape[1])), samples])
        out = np.zeros_like(full)
        out[: min(len(samples), len(full))] = samples[: len(full)]
        return out, lag

    (every, lag_all), (without, lag_without) = lined_up(args.session_all), lined_up(args.session_without)
    ref, ses = full - off, every - without
    mix = rms(full)
    print(f"{args.seconds:.0f} s from {args.start:.1f} s; Session lined up {lag_all} and {lag_without} samples late")
    print(f"the mix: REAPER {db(mix):.2f} dBFS, Session (every stand-in) {db(rms(every)):.2f} dBFS")
    print(f"the family's contribution, against the mix: REAPER {db(rms(ref)) - db(mix):+.1f} dB, Session {db(rms(ses)) - db(mix):+.1f} dB")
    centres = [63, 125, 250, 500, 1000, 2000, 4000, 8000, 16000]

    def octaves(x):
        power = np.abs(np.fft.rfft(x.mean(axis=1))) ** 2
        freq = np.fft.rfftfreq(len(x), 1 / rate)
        return [10 * np.log10(power[(freq >= c / np.sqrt(2)) & (freq < c * np.sqrt(2))].sum() + 1e-30) for c in centres]

    r, s = octaves(ref), octaves(ses)
    print("octave bands, Session − REAPER, dB: " + "  ".join(f"{c} Hz {b - a:+.1f}" for c, a, b in zip(centres, r, s)))
    if rms(ref) > 0 and rms(ses) > 0:
        corr = float(np.sum(ref * ses) / np.sqrt(np.sum(ref * ref) * np.sum(ses * ses)))
        print(f"alike: residual {db(rms(ses - ref)) - db(rms(ref)):.1f} dB against REAPER's contribution, correlation {corr:+.2f}")


if __name__ == "__main__":
    main()
