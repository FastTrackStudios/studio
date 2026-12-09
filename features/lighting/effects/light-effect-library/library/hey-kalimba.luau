-- Hey!: per frame, on a row of bars (the wall or the floor). The kalimba's
-- eighths as a soft ripple running across the bars from stage left to right,
-- one cell lifted at a time, never far from the look: the verses' heartbeat.
return {
	family = "intensity",
	about = "a soft ripple across the bars on the eighths, left to right, never far from the look — the kalimba",
	kind = "continuous",
	weight = "light",
	tags = { "ripple", "eighths", "bars" },
	song = "Hey!",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { depth = { default = 0.5, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local pos = (f.x + 3.6) / 7.2                       -- 0 stage right .. 1 stage left
		local wave = (ctx.beats / 4 - pos) % 1               -- one sweep a bar
		local eighth = 1 - (ctx.beats * 2 % 1)               -- a tick on every eighth
		local lit = math.clamp(1 - math.abs(wave - 0.5) * 4, 0, 1) * (0.6 + 0.4 * eighth)
		return { Dimmer = { rel = -p.depth * (1 - lit) } }
	end,
}
