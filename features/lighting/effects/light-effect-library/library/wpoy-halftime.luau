-- WORST PART OF YOU: per frame. The towers in Bridge 2 (the artist: "the towers, kind
-- of what it was doing there was actually kind of cool, where it was like
-- slower changes because of the halftime"): one tower at a time takes the
-- light, a change every two beats, eased, while the rest stutters. Rides a look at full.
return {
	family = "intensity",
	about = "the towers changing slowly, halftime: one tower at a time takes the light, a change every two beats — from WORST PART OF YOU",
	kind = "continuous",
	weight = "light",
	tags = { "halftime", "towers" },
	song = "WORST PART OF YOU",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig; assumes room138 lamp counts",
	params = { beats = { default = 2, min = 0.5, max = 8 }, low = { default = 0.15, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local tower = math.clamp(math.floor((f.x + 4.2) / 1.8), 0, 3)
		local order = {0, 2, 1, 3}
		local step = math.floor(ctx.beats / p.beats)
		local into = (ctx.beats / p.beats) % 1
		local now = order[(step % 4) + 1]
		local before = order[((step - 1) % 4) + 1]
		local e = math.clamp(into * 3, 0, 1)
		local level = p.low
		if tower == now then level = p.low + (1 - p.low) * e end
		if tower == before then level = math.max(level, 1 - (1 - p.low) * e) end
		return { Dimmer = { rel = level - 1 } }
	end,
}
