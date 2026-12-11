-- Sad But True: per frame. The verse and chorus riff is heavy and slow
-- (~89 bpm, moving): the towers hit full on every beat and sink, the low
-- rows hanging on longer than the top ones, so each beat lands like a
-- weight dropped from the top. Rides the look (relative).
return {
	family = "intensity",
	about = "every beat lands like a weight: the towers hit full and sink, the top rows first and the low rows last — a slow heavy riff on the tower matrix",
	kind = "continuous",
	weight = "heavy",
	tags = { "riff", "weight", "towers" },
	song = "Sad But True",
	params = { floor = { default = 0.25, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local h = f.height   -- 1 at the top
		local len = 0.45 + 0.5 * (1 - h)                               -- beats each row holds
		local v = math.clamp(1 - ctx.beat_phase / len, 0, 1) ^ 1.3
		local level = p.floor + (1 - p.floor) * v
		return { Dimmer = { rel = level - 1 } }
	end,
}
