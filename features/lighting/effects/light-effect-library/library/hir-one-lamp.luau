-- Heart Isn't Ready: per frame, on the tower matrix. "All the lights are off
-- and just one of the lights in the back at a time are turning on … in sync"
-- (the artist, Chorus 1): one lamp lit at a time, a new one on every eighth, in a
-- fixed scattered order through all 24; the rest of the towers dark.
return {
	family = "intensity",
	about = "one tower lamp at a time, a new one every eighth in a fixed scattered order, the rest dark — from Heart Isn't Ready",
	kind = "continuous",
	weight = "light",
	tags = { "scatter", "single", "eighths" },
	song = "Heart Isn't Ready",
	params = { per_beat = { default = 2, min = 1, max = 4 } },
	frame = function(ctx, f, p)
		local n = math.floor(ctx.beats * p.per_beat) % 24
		-- a fixed scatter of the 24 places (7 and 24 share no factor: each step one lamp)
		local mine = ((f.index * 7 + 3) % math.max(1, f.count)) == n % math.max(1, f.count)
		return { Dimmer = { rel = if mine then 0 else -1 } }
	end,
}
