-- For You: per frame, on the movers. The beams swinging across the stage on
-- every chord change (two bars), one way then the other, easing in and out:
-- the chord sweeps, in the air.
return {
	family = "movement",
	about = "the beams swinging across the stage on every two-bar chord change, one way then back, eased — from For You",
	kind = "move",
	weight = "light",
	tags = { "beams", "sweep" },
	song = "For You",
	params = { bars = { default = 2, min = 1, max = 8 }, pan = { default = 40, min = 0, max = 90 } },
	frame = function(ctx, f, p)
		local len = 4 * p.bars
		local n = math.floor(ctx.beats / len)
		local t = math.clamp((ctx.beats % len) / 3, 0, 1)    -- the swing takes three beats
		local e = t * t * (3 - 2 * t)
		local from = if n % 2 == 0 then -1 else 1
		return { Pan = { rel = p.pan * from * (1 - 2 * e) }, Tilt = { rel = -6 * math.sin(math.pi * e) } }
	end,
}
