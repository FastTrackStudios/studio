-- No One Knows: per frame. The tags: a bright band falling from the top of
-- every tower to the bottom once a beat (the rest dark), so the matrix
-- reads as rain hammering down with the riff. Rides the look (relative).
return {
	family = "intensity",
	about = "a bright band falling from the top of the towers to the bottom on every beat, dark around it — a riff tag",
	kind = "continuous",
	weight = "heavy",
	tags = { "fall", "towers", "beat" },
	song = "No One Knows",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { beats = { default = 1, min = 0.25, max = 4 }, width = { default = 0.35, min = 0.1, max = 1 } },
	frame = function(ctx, f, p)
		local ph = (ctx.beats / p.beats) % 1                         -- 0 at the top of the beat
		local h = math.clamp((f.z - 0.4) / 1.15, 0, 1)                -- 1 at the top lamp
		local d = math.abs((1 - h) - ph)
		local v = math.clamp(1 - d / p.width, 0, 1)
		return { Dimmer = { rel = v - 1 } }
	end,
}
