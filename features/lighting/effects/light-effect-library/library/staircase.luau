-- a band climbing each column, each a step behind the one to its stage right, a staircase across the rig every two bars — tense verses and slow builds
return {
	family = "intensity",
	about = "a band climbing each column, each a step behind the one to its stage right, a staircase across the rig every two bars — tense verses and slow builds",
	kind = "continuous",
	weight = "medium",
	tags = { "climb", "staircase", "riser" },
	params = { bars = { default = 2, min = 0.5, max = 8 }, depth = { default = 0.85, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local lag = (f.side + 1) / 2 * 0.5
		local t = (ctx.beats / (4 * p.bars) - lag) % 1
		local d = math.abs(f.height - t)
		d = math.min(d, 1 - d)
		local lit = math.clamp(1 - d * 4, 0, 1)
		return { Dimmer = { rel = -p.depth * (1 - lit) } }
	end,
}
