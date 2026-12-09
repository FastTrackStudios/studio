-- Seven Nation Army: per frame. The army marching: the kick stomps every
-- quarter, and on each one a band of light steps up the towers one row,
-- bottom to top over six beats, hitting hard and fading before the next
-- step. The rest of the tower stays a low glow. Rides the look (relative).
return {
	family = "intensity",
	about = "a band of light stepping up the towers one row on every quarter, bottom to top over six beats — the stomp of the march, on the tower matrix",
	kind = "continuous",
	weight = "medium",
	tags = { "march", "climb", "towers" },
	song = "Seven Nation Army",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { glow = { default = 0.12, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local h = math.clamp((f.z - 0.457) / (1.524 - 0.457), 0, 1)   -- 0 bottom row .. 1 top
		local row = math.round(h * 5)                                  -- 0..5
		local step = math.floor(ctx.beats + 0.001) % 6
		local hit = (1 - ctx.beat_phase) ^ 1.5
		local level = p.glow
		if row == step then level = math.max(level, 0.35 + 0.65 * hit) end
		if row == (step + 5) % 6 and ctx.beat_phase < 0.25 then level = math.max(level, 0.3) end  -- the step it left
		return { Dimmer = { rel = level - 1 } }
	end,
}
