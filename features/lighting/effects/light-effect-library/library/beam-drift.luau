-- each beam on a slow wide ellipse a quarter-cycle after the next, a few bars a cycle — the room gently in motion under a dark look
return {
	family = "movement",
	about = "each beam on a slow wide ellipse a quarter-cycle after the next, a few bars a cycle — the room gently in motion under a dark look",
	kind = "move",
	weight = "light",
	tags = { "beams", "drift" },
	params = { bars = { default = 4, min = 1, max = 16 }, pan = { default = 30, min = 0, max = 90 }, tilt = { default = 12, min = 0, max = 45 } },
	frame = function(ctx, f, p)
		local a = 2 * math.pi * (ctx.beats / (4 * p.bars) + f.index / math.max(1, f.count))
		return { Pan = { rel = p.pan * math.sin(a) }, Tilt = { rel = p.tilt * math.cos(a) } }
	end,
}
