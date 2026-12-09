-- Fire: per frame. Each tower is a flame: the light licks up and down it,
-- every tower at its own rate, the top guttering. It breathes on the half bar. Rides a look at full (relative,
-- added): `scale` is how bright the flame gets; the look's colour is the fire's.
local function seed(x: number): number return (math.sin(x * 12.9898) * 43758.5453) % 1 end

return {
	family = "intensity",
	about = "each tower a flame licking up and down at its own rate, guttering at the top, breathing on the half bar — the fire on the towers",
	kind = "continuous",
	weight = "medium",
	tags = { "fire", "flicker", "towers" },
	song = "Fire",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { height = { default = 0.6, min = 0, max = 1 }, scale = { default = 1, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local h = math.clamp((f.z - 0.45) / 1.08, 0, 1)           -- 0 bottom lamp, 1 top
		local tower = math.floor((f.x + 4) * 2)                      -- a seed per tower
		local s1, s2, s3 = seed(tower), seed(tower + 7), seed(tower + 13)
		local t = ctx.secs
		local breathe = 0.5 + 0.5 * math.cos(2 * math.pi * ((ctx.beats / 2) % 1))   -- up on the half bar
		local flame = p.height * (0.55 + 0.3 * breathe)
			+ 0.12 * math.sin(2 * math.pi * (1.3 * t + s1))
			+ 0.08 * math.sin(2 * math.pi * (3.7 * t + s2))
			+ 0.05 * math.sin(2 * math.pi * (7.9 * t + s3))
		local lit = math.clamp((flame - h) * 4 + 0.5, 0, 1)          -- soft edge at the flame's tip
		local gutter = 0.75 + 0.25 * math.sin(2 * math.pi * (9 * t + s2 + h))
		return { Dimmer = { rel = p.scale * lit * gutter - 1 } }  -- over a look at full: the flame at `scale`
	end,
}
