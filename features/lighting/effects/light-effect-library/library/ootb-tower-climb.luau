-- Out Of The Black: per frame. A band of light climbing each tower, every
-- tower a step behind the one to its left: a staircase across the back
-- every two bars. Rides the look's level (relative).
return {
	family = "intensity",
	about = "a band of light climbing each tower, each a step behind the one to its left, a staircase across the back every two bars — the verses, tense and slow",
	kind = "continuous",
	weight = "medium",
	tags = { "climb", "towers", "staircase" },
	song = "Out Of The Black",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { bars = { default = 2, min = 0.5, max = 8 }, depth = { default = 0.85, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local h = math.clamp((f.z - 0.5) / 1.0, 0, 1)
		local lag = math.clamp((f.x + 3.6) / 6.2, 0, 1) * 0.5   -- stage right leads
		local t = (ctx.beats / (4 * p.bars) - lag) % 1
		local d = math.abs(h - t)
		d = math.min(d, 1 - d)
		local lit = math.clamp(1 - d * 4, 0, 1)
		return { Dimmer = { rel = -p.depth * (1 - lit) } }
	end,
}
