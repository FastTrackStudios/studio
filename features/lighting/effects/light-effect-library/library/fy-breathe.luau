-- For You: per frame. A slow swell over `bars` bars, from `low` of the look up
-- to all of it and back, drifting a little across the stage (each fixture by
-- where it hangs) so a row of bars breathes like a wave, not a blink.
return {
	family = "intensity",
	about = "a slow swell from low to the look and back over two bars, drifting across the stage like a wave — from For You",
	kind = "continuous",
	weight = "light",
	tags = { "breathe", "wave" },
	song = "For You",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { bars = { default = 2, min = 0.5, max = 8 }, low = { default = 0.4, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local x = (f.x + 3.6) / 7.2
		local s = 0.5 - 0.5 * math.cos(2 * math.pi * (ctx.beats / (4 * p.bars) - x * 0.5))
		return { Dimmer = { rel = -(1 - p.low) * (1 - s) } }
	end,
}
