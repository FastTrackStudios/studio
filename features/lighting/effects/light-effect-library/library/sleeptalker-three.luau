-- Sleeptalker: per frame. The outro's meter change: the riff falls into
-- threes (kick, kick, kick, snare across three beats), and so do the
-- towers. Each cycle the light climbs the towers in three steps on the
-- kicks (bottom, middle, top) and the snare cracks the whole tower full and
-- white. Fixtures without height (the wall) pulse whole on the same cycle.
-- `offset` is where a cycle starts, in beats from the song's start, modulo 3.
local function decay(t: number, len: number): number -- 1 at the hit, gone after len beats
	if t < 0 or t >= len then return 0 end
	return (1 - t / len) ^ 2
end

return {
	family = "intensity",
	about = "the outro's threes: the light climbing the towers on three kicks and the snare cracking them white, a cycle of three beats — for a riff that leaves 4/4",
	kind = "continuous",
	weight = "medium",
	tags = { "threes", "climb", "snare" },
	song = "Sleeptalker",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { offset = { default = 0, min = 0, max = 2 }, whiten = { default = 0.7, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local c = (ctx.beats - p.offset) % 3
		local k1, k2, k3 = decay(c, 0.7), decay(c - 0.75, 0.7), decay(c - 1.5, 0.5)
		local snare = decay(c - 2, 0.9)
		local level
		if f.z > 0.4 then
			local h = math.clamp((f.z - 0.5) / 1.0, 0, 1)    -- 0 bottom .. 1 top
			local band = if h < 0.34 then k1 elseif h < 0.67 then k2 else k3
			level = math.max(0.12, band, snare)
		else
			level = math.max(0.15, k1 * 0.8, k2 * 0.6, k3 * 0.6, snare)
		end
		local w = snare * p.whiten
		return {
			Dimmer = { rel = level - 1 },
			["ColorAdd.White"] = { rel = w },
			["ColorAdd.Green"] = { rel = w * 0.7 },
			["ColorAdd.Blue"] = { rel = w * 0.7 },
		}
	end,
}
