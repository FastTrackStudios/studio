-- WORST PART OF YOU: per frame. The eighth-note builds (the artist: "eighth note
-- build at 23", "33 eighths"): every eighth a hit, each brighter than the one
-- before over the clip's `beats`, cut short so the gaps show. Rides a look at full.
return {
	family = "intensity",
	about = "an eighth-note build: a hit on every eighth, each brighter than the last over the clip, the gaps dark — from WORST PART OF YOU",
	kind = "build",
	weight = "heavy",
	tags = { "riser", "eighths" },
	song = "WORST PART OF YOU",
	params = { beats = { default = 8, min = 1, max = 64 }, from = { default = 0.25, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local q = math.clamp(ctx.beats / p.beats, 0, 1)
		local into = (ctx.beats * 2) % 1
		local env = math.clamp(1 - into * 1.6, 0, 1)
		local level = (p.from + (1 - p.from) * q) * env
		return { Dimmer = { rel = level - 1 } }
	end,
}
