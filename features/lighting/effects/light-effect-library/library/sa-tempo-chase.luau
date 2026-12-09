-- She's American: per frame. The instrumental speeding up: a bright band
-- running across the towers left to right once a beat (so it quickens with
-- the tempo ramp, 95 to 116), the rest of the rig rising from a glow to
-- full over the clip — "the lighting gets more intense over time".
-- Rides the look's level (relative).
return {
	family = "intensity",
	about = "a bright band running across the rig once a beat while everything rises from a glow to full over the clip — a speeding-up instrumental",
	kind = "build",
	weight = "medium",
	tags = { "chase", "riser" },
	song = "She's American",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { beats = { default = 28, min = 2, max = 64 }, floor = { default = 0.1, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local grow = math.clamp(ctx.beats / p.beats, 0, 1)
		local pos = (f.x + 4) / 7.2                                    -- 0 left .. 1 right
		local d = (ctx.beat_phase - pos) % 1
		local band = math.clamp(1 - d * 4, 0, 1)
		local base = p.floor + (0.75 - p.floor) * grow
		local level = math.max(base, band * (0.4 + 0.6 * grow))
		return { Dimmer = { rel = level - 1 } }
	end,
}
