-- For You: per frame, on the movers. Floaty beams: each head on a slow wide
-- ellipse, a quarter of a cycle after the next, `bars` a cycle — the room
-- gently in motion, never a jerk.
return {
	family = "movement",
	about = "each beam on a slow wide ellipse a quarter-cycle after the next — floaty, never a jerk",
	kind = "move",
	weight = "light",
	tags = { "beams", "drift", "ellipse" },
	song = "For You",
	params = { bars = { default = 4, min = 1, max = 16 }, pan = { default = 30, min = 0, max = 90 }, tilt = { default = 12, min = 0, max = 45 } },
	frame = function(ctx, f, p)
		local a = 2 * math.pi * (ctx.beats / (4 * p.bars) + f.index / math.max(1, f.count))
		return { Pan = { rel = p.pan * math.sin(a) }, Tilt = { rel = p.tilt * math.cos(a) } }
	end,
}
