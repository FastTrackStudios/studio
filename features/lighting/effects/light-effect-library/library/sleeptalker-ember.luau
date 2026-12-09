-- Sleeptalker: per frame. The DownChorus, complete silhouette: only the
-- feet of the towers glow, like coals, breathing over two bars, each tower
-- a little out of step with the next so the glow drifts across the back.
-- Rides the look's level (relative: the look at full, this sets it).
return {
	family = "intensity",
	about = "embers at the foot of the towers breathing over two bars, drifting tower to tower — light behind a silhouette, never on it",
	kind = "continuous",
	weight = "light",
	tags = { "ember", "glow", "towers" },
	song = "Sleeptalker",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { bars = { default = 2, min = 0.5, max = 8 }, floor = { default = 0.04, min = 0, max = 1 }, top = { default = 0.7, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local h = math.clamp((f.z - 0.5) / 1.0, 0, 1)        -- 0 at the foot
		local foot = (1 - h) ^ 2.2                             -- the top rows stay dark
		local drift = (f.x + 4) / 8                            -- stage right to left, 0..1
		local breath = 0.5 - 0.5 * math.cos(((ctx.beats / (4 * p.bars)) - drift * 0.5) * 2 * math.pi)
		local level = p.floor + (p.top - p.floor) * foot * (0.3 + 0.7 * breath)
		return { Dimmer = { rel = level - 1 } }
	end,
}
