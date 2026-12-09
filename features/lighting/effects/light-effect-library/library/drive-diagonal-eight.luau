-- Drive To LA: per frame. Pre-chorus 2: the beams crossing on the diagonals,
-- a lazy figure eight that doesn't read as one ("some, like, cross diagonal
-- movement, almost figure eight, but, like, you don't look at it and go,
-- that's a figure eight"), the two sides mirrored so they cross mid-stage.
-- Two bars a cycle. Relative to the position under it.
return {
	family = "movement",
	about = "the beams crossing on the diagonals in a lazy, mirrored figure eight, two bars a cycle — a pre-chorus",
	kind = "move",
	weight = "light",
	tags = { "beams", "figure-eight" },
	song = "Drive To LA",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { bars = { default = 2, min = 0.5, max = 8 }, pan = { default = 35, min = 0, max = 90 }, tilt = { default = 18, min = 0, max = 60 } },
	frame = function(ctx, f, p)
		local a = 2 * math.pi * ctx.beats / (4 * p.bars)
		local side = if f.x < -0.6 then 1 else -1
		local skew = if f.index % 2 == 0 then 0 else 0.6               -- not quite in step
		return {
			Pan = { rel = side * p.pan * math.sin(a + skew) },
			Tilt = { rel = p.tilt * math.sin(2 * a + skew) },
		}
	end,
}
