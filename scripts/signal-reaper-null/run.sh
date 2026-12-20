#!/usr/bin/env bash
# Signal under REAPER against Session: the instrument null test's Signal half
# (docs/specs/clap-timeline-notes.md, "Session against REAPER").
#
#   scripts/signal-reaper-null/run.sh [OUT] [BLOCK...]     (default /tmp/signal-null, 64 1024)
#
# 1. Session's half (the ignored engine test): the proof patch, Session's
#    bounce from the timeline, and the same notes on the virtual keyboard.
# 2. A scratch REAPER project per block size (the phrase as a MIDI item,
#    Signal's CLAP on the track), rendered by a REAPER of its own: a fresh
#    resource folder (-cfgfile), the dummy audio device, `-renderproject`
#    (it renders and exits). The owner's REAPER and projects are untouched.
# 3. Every render nulled against every other.
#
# REAPER needs an X display: run it inside a test desktop (DISPLAY set).
set -euo pipefail
out="${1:-/tmp/signal-null}"
shift || true
blocks=("${@:-64 1024}")
[ "${#blocks[@]}" -eq 1 ] && read -r -a blocks <<<"${blocks[0]}"
: "${DISPLAY:?REAPER needs an X display: run inside a test desktop}"
root="$(git rev-parse --show-toplevel)"
here="$root/scripts/signal-reaper-null"
mkdir -p "$out"

SIGNAL_NULL_DIR="$out" devenv shell -- cargo test -p studio-engine --lib -- signal_clap::reaper_null_session_half --ignored
bundle="$root/target/debug/test-plugins/signal"
patch="$out/patch/library.styx"

# The phrase (the engine tests' PHRASE, no controller), 960 ticks a beat.
events=$(python3 -I - <<'PY'
phrase = [(60, 0.0, 2.05, 90), (62, 2.0, 2.05, 30), (64, 4.0, 2.05, 110), (65, 6.0, 2.0, 100)]
evs = []
for p, s, l, v in phrase:
    evs += [(round(s * 960), 1, f"90 {p:02x} {v:02x}"), (round((s + l) * 960), 0, f"80 {p:02x} 00")]
prev = 0
for t, _, b in sorted(evs):
    print(f"        E {t - prev} {b}")
    prev = t
print(f"        E {9 * 960 - prev} b0 7b 00")
PY
)

renders=()
for bs in "${blocks[@]}"; do
  d="$out/reaper-$bs"
  rm -rf "$d" && mkdir -p "$d"
  cat >"$d/null.rpp" <<RPP
<REAPER_PROJECT 0.1 "7.0" 1700000000
  RENDER_FILE "$d/reaper.wav"
  RENDER_PATTERN ""
  RENDER_FMT 0 2 48000
  RENDER_1X 0
  RENDER_RANGE 1 0 0 18 1000
  RENDER_RESAMPLE 3 0 1
  RENDER_ADDTOPROJ 0
  RENDER_STEMS 0
  RENDER_DITHER 0
  <RENDER_CFG
    ZXZhdyAAAQ==
  >
  SAMPLERATE 48000 0 0
  TEMPO 120 4 4 0
  <TRACK
    NAME "Signal"
    NCHAN 2
    <FXCHAIN
      BYPASS 0 0 0
      <CLAP "CLAP: Signal (FastTrackStudio)" com.fasttrackstudio.signal ""
      >
      WAK 0 0
    >
    <ITEM
      POSITION 0
      LENGTH 4.5
      LOOP 0
      NAME "phrase"
      <SOURCE MIDI
        HASDATA 1 960 QN
$events
      >
    >
  >
>
RPP
  # linux_audio_mode 2: the dummy device (no JACK or PulseAudio client); the
  # render runs in its blocks.
  printf '[REAPER]\nclap_path_linux-x86_64=%s\nlinux_audio_mode=2\nlinux_audio_bsize=%s\nrenderbsnew=%s\nlinux_audio_srate=48000\nrenderclosewhendone=1\n' \
    "$bundle" "$bs" "$bs" >"$d/reaper.ini"
  SIGNAL_CLAP_PATCH="$patch" timeout 120 reaper -cfgfile "$d/reaper.ini" -nosplash -ignoreerrors -renderproject "$d/null.rpp" >"$d/run.log" 2>&1
  grep -a -o 'activated offline=[a-z]* max_block=[0-9]*' "$d/run.log" | tail -1 | sed "s/^/REAPER, blocks of $bs: /"
  renders+=("reaper$bs=$d/reaper.wav")
done

python3 -I "$here/null.py" "${renders[@]}" "keys=$out/session-keys.wav" "bounce=$out/session-bounce.wav"
