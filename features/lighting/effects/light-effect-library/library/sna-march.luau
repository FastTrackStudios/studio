-- Seven Nation Army: per frame. The army marching: the kick stomps every
-- quarter, and on each one a band of light steps up the towers one row,
-- bottom to top, a row a beat, hitting hard and fading before the next
-- step. The rest of the tower stays a low glow. Rides the look (relative).
return {
	family = "intensity",
	about = "a band of light stepping up the towers one row on every quarter, bottom to top, a row a beat — the stomp of the march, on the tower matrix",
	kind = "continuous",
	weight = "medium",
	tags = { "march", "climb", "towers" },
	song = "Seven Nation Army",
	params = { glow = { default = 0.12, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local rows = math.max(1, f.rows)
		local row = f.row                                              -- 0 the bottom row
		local step = math.floor(ctx.beats + 0.001) % rows
		local hit = (1 - ctx.beat_phase) ^ 1.5
		local level = p.glow
		if row == step then level = math.max(level, 0.35 + 0.65 * hit) end
		if row == (step + rows - 1) % rows and ctx.beat_phase < 0.25 then level = math.max(level, 0.3) end  -- the step it left
		return { Dimmer = { rel = level - 1 } }
	end,
}
