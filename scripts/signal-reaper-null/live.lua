-- Live keys over Signal's timeline in REAPER (scripts/signal-reaper-null/run.sh).
-- Once the project is in: arm Signal's track on the Virtual MIDI Keyboard,
-- monitor it, record its own output, play the item, and play two keys an
-- octave over the phrase (72, then 74 legato from it); then stop. The take
-- is on disk from the stop (REAPER then asks what to do with it, and run.sh
-- ends this REAPER, its own, by its timeout). REAPER 7.86 silently doesn't
-- run a script given from inside its resource folder or from this
-- repository's folder (seen): run.sh copies it beside the scratch folder.
local t0 = reaper.time_precise()
local started, i = nil, 1
local keys = { {0.25, 0x90, 72, 100}, {0.50, 0x90, 74, 100}, {0.55, 0x80, 72, 0}, {1.20, 0x80, 74, 0} }
local function loop()
  local now = reaper.time_precise()
  if not started then
    local tr = reaper.GetTrack(0, 0)
    if tr and now - t0 > 1.0 then
      reaper.SetMediaTrackInfo_Value(tr, "I_RECINPUT", 4096 + (62 << 5))
      reaper.SetMediaTrackInfo_Value(tr, "I_RECMON", 1)
      reaper.SetMediaTrackInfo_Value(tr, "I_RECMODE", 1)
      reaper.SetMediaTrackInfo_Value(tr, "I_RECARM", 1)
      reaper.SetEditCurPos(0, false, false)
      reaper.CSurf_OnRecord()
      started = now
    end
    reaper.defer(loop)
    return
  end
  local t = now - started
  while i <= #keys and t >= keys[i][1] do
    reaper.StuffMIDIMessage(0, keys[i][2], keys[i][3], keys[i][4])
    i = i + 1
  end
  if t < 4.2 then
    reaper.defer(loop)
  else
    reaper.CSurf_OnStop()
  end
end
reaper.defer(loop)
