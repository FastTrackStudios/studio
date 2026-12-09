-- She's American: per frame. The verses' ambient bars: a slow, soft swell
-- rolling sideways across the rig, two bars a pass, never to black — the
-- washy half of "switching back and forth between the ambient washy thing
-- and the very straight staccato style". Rides the look's level (relative).
return {
	family = "intensity",
	about = "a slow soft swell rolling sideways across the rig, two bars a pass, never to black — an ambient bar",
	kind = "continuous",
	weight = "light",
	tags = { "wave", "ambient" },
	song = "She's American",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { depth = { default = 0.55, min = 0, max = 1 }, bars = { default = 2, min = 0.5, max = 8 } },
	frame = function(ctx, f, p)
		local ph = ctx.beats / (4 * p.bars) - (f.x + 4) / 8
		local s = 0.5 + 0.5 * math.sin(2 * math.pi * ph)
		return { Dimmer = { rel = -p.depth * (1 - s) } }
	end,
}
