-- Drive To LA: per frame. The bridge: the light hitting on each clap (2 and
-- 4), dim and bright by turns ("kind of like dim, just bright, dim, bright"),
-- sagging to a glow between. Rides the look's level (relative).
local heard = { drums = false }

return {
	family = "intensity",
	about = "a hit on each clap, dim and bright by turns, a glow between — a bridge",
	kind = "continuous",
	weight = "medium",
	tags = { "clap", "pulse" },
	song = "Drive To LA",
	params = { glow = { default = 0.15, min = 0, max = 1 }, dim = { default = 0.45, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local beat = ctx.bar_phase * 4                         -- 0..4
		local since = (beat - 1) % 2                           -- beats since the last clap (2 or 4)
		local bright = (beat >= 3 or beat < 1)                 -- the clap on 4 is the bright one
		local peak = if bright then 1 else p.dim
		local env = math.clamp(1 - since / 1.2, 0, 1) ^ 2
		return { Dimmer = { rel = (p.glow + (peak - p.glow) * env) - 1 } }
	end,
}
