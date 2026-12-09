-- She's American: per frame. The verses' straight, staccato bars: the light
-- chopped on every eighth, on for the front of it and dead for the rest,
-- like the band's clipped hits. Rides the look's level (relative).
return {
	family = "intensity",
	about = "the light chopped on every eighth, on for the front of it and dead after — a staccato bar",
	kind = "continuous",
	weight = "medium",
	tags = { "staccato", "eighths" },
	song = "She's American",
	params = { duty = { default = 0.32, min = 0.1, max = 0.9 } },
	frame = function(ctx, f, p)
		local ph = (ctx.beats * 2) % 1
		return { Dimmer = { rel = if ph < p.duty then 0 else -1 } }
	end,
}
