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
#    Each is rendered twice: without the timeline extension (Signal plays
#    the live version) and with it in that REAPER's UserPlugins
#    (docs/specs/reaper-timeline-notes.md: the playback version). And once
#    more with Signal as item FX (on the item's take, not the track), with
#    the extension: the take's own timeline.
# 3. Every render nulled against every other; exits 1 unless REAPER without
#    the extension is Session playing the notes live, and REAPER with it (on
#    the track or on the item) is Session's bounce from the timeline,
#    exactly.
# 4. Live keys over the timeline: REAPER plays the item (with the extension)
#    in real time on the dummy device while `live.lua` plays two keys on the
#    Virtual MIDI Keyboard into the armed, monitored track and records the
#    track's output; `live_check.py` finds the timeline on its grid and the
#    keys played live (REAPER marks no live input: Signal tells them apart).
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
devenv shell -- cargo build -p signal-reaper-extension
bundle="$root/target/debug/test-plugins/signal"
extension="$root/target/debug/libreaper_fts_timeline.so"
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
exact=()
for bs in "${blocks[@]}"; do
  for with in no yes; do
    d="$out/reaper-$bs-extension-$with"
    rm -rf "$d" && mkdir -p "$d"
    sed "s#@OUT@#$d#" >"$d/null.rpp" <<RPP
<REAPER_PROJECT 0.1 "7.0" 1700000000
  RENDER_FILE "@OUT@/reaper.wav"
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
    if [ "$with" = yes ]; then
      mkdir -p "$d/UserPlugins" && cp "$extension" "$d/UserPlugins/reaper_fts_timeline.so"
    fi
    SIGNAL_CLAP_PATCH="$patch" timeout 120 reaper -newinst -cfgfile "$d/reaper.ini" -nosplash -ignoreerrors -renderproject "$d/null.rpp" >"$d/run.log" 2>&1
    echo "REAPER, blocks of $bs, extension $with: $(grep -a -o 'activated offline=[a-z]* max_block=[0-9]*' "$d/run.log" | tail -1); $(grep -a -o 'timeline-notes[^ ]* offered\|everything plays live' "$d/run.log" | tail -1)"
    if [ "$with" = yes ]; then
      name="reaper${bs}ext" && exact+=("$name=bounce")
    else
      name="reaper$bs" && exact+=("$name=keys")
    fi
    renders+=("$name=$d/reaper.wav")
  done
done

# Item FX: Signal on the item's take instead of the track.
d="$out/reaper-item-fx"
rm -rf "$d" && mkdir -p "$d/UserPlugins"
cp "$extension" "$d/UserPlugins/reaper_fts_timeline.so"
python3 -I - "$out/reaper-${blocks[0]}-extension-yes" "$d" <<'PY'
import sys
src, d = sys.argv[1], sys.argv[2]
rpp = open(f'{src}/null.rpp').read().replace(src, d)
start = rpp.index('    <FXCHAIN')
end = rpp.index('    >\n', rpp.index('      WAK 0 0', start)) + len('    >\n')
rpp = rpp[:start] + rpp[end:]
take_fx = (
    '      <TAKEFX\n'
    '        BYPASS 0 0 0\n'
    '        <CLAP "CLAP: Signal (FastTrackStudio)" com.fasttrackstudio.signal ""\n'
    '        >\n'
    '        WAK 0 0\n'
    '      >\n'
)
source_end = rpp.index('      >\n', rpp.index('      <SOURCE MIDI')) + len('      >\n')
rpp = rpp[:source_end] + take_fx + rpp[source_end:]
open(f'{d}/null.rpp', 'w').write(rpp)
PY
cp "$out/reaper-${blocks[0]}-extension-yes/reaper.ini" "$d/reaper.ini"
SIGNAL_CLAP_PATCH="$patch" timeout 120 reaper -newinst -cfgfile "$d/reaper.ini" -nosplash -ignoreerrors -renderproject "$d/null.rpp" >"$d/run.log" 2>&1
echo "REAPER, Signal as item FX, extension yes: $(grep -a -o 'timeline-notes[^ ]* offered\|everything plays live' "$d/run.log" | tail -1)"
renders+=("itemfx=$d/reaper.wav")
exact+=("itemfx=bounce")

python3 -I "$here/null.py" "${renders[@]}" "keys=$out/session-keys.wav" "bounce=$out/session-bounce.wav" --exact "${exact[@]}"

# Live keys over the timeline, in real time.
d="$out/reaper-live"
rm -rf "$d" && mkdir -p "$d/UserPlugins" "$d/rec"
cp "$extension" "$d/UserPlugins/reaper_fts_timeline.so"
cp "$here/live.lua" "$out/live.lua"
sed "s#$out/reaper-${blocks[0]}-extension-yes#$d#; s#^  SAMPLERATE 48000 0 0#  RECORD_PATH \"$d/rec\" \"\"\n  SAMPLERATE 48000 0 0#" \
  "$out/reaper-${blocks[0]}-extension-yes/null.rpp" >"$d/live.rpp"
printf '[REAPER]\nclap_path_linux-x86_64=%s\nlinux_audio_mode=2\nlinux_audio_bsize=512\nlinux_audio_srate=48000\n' "$bundle" >"$d/reaper.ini"
# Its own REAPER (-newinst: never handed to a REAPER already running),
# ended by the timeout once the take is down (124: what timeout reports).
status=0
(cd "$d" && SIGNAL_CLAP_PATCH="$patch" timeout 20 reaper -newinst -cfgfile "$d/reaper.ini" -nosplash -ignoreerrors "$d/live.rpp" "$out/live.lua" >"$d/run.log" 2>&1) || status=$?
[ "$status" -eq 0 ] || [ "$status" -eq 124 ]
python3 -I "$here/live_check.py" "$d"/rec/*.wav
