-- Drive To LA: per frame. The tags: everything dim but one lamp on the
-- towers, stepping to the next on every eighth with the synth ("a single
-- light on … the towers, matching that synth note … just one light
-- moving"): down tower 1, across, up tower 2, … a snake through the matrix.
-- Rides the look's level (relative).
return {
	family = "intensity",
	about = "one lamp lit at a time, stepping through the columns (down one, up the next) on every eighth — a synth line",
	kind = "continuous",
	weight = "medium",
	tags = { "walker", "eighths" },
	song = "Drive To LA",
	params = { glow = { default = 0.06, min = 0, max = 0.5 } },
	frame = function(ctx, f, p)
		local tower = f.column                 -- columns from stage right
		local row = f.rows - 1 - f.row          -- 0 at the top
		local pos = tower * f.rows + (if tower % 2 == 0 then row else f.rows - 1 - row)
		local cells = math.max(1, f.columns * f.rows)
		local step = math.floor(ctx.beats * 2) % cells
		local tail = (step - pos) % cells
		local level = if tail == 0 then 1 elseif tail == 1 then 0.25 else p.glow
		return { Dimmer = { rel = level - 1 } }
	end,
}
