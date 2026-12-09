-- Drive To LA: per frame. The tags: everything dim but one lamp on the
-- towers, stepping to the next on every eighth with the synth ("a single
-- light on … the towers, matching that synth note … just one light
-- moving"): down tower 1, across, up tower 2, … a snake through the matrix.
-- Rides the look's level (relative).
return {
	family = "intensity",
	about = "one lamp lit at a time, stepping through the tower matrix on every eighth — a synth line",
	kind = "continuous",
	weight = "medium",
	tags = { "walker", "eighths" },
	song = "Drive To LA",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { glow = { default = 0.06, min = 0, max = 0.5 } },
	frame = function(ctx, f, p)
		local tower = if f.x < -2.8 then 0 elseif f.x < -0.6 then 1 elseif f.x < 1.7 then 2 else 3  -- left to right
		local row = math.clamp(math.floor((1.62 - f.z) / 0.2133 + 0.5), 0, 5)   -- 0 top .. 5 bottom
		local pos = tower * 6 + (if tower % 2 == 0 then row else 5 - row)
		local step = math.floor(ctx.beats * 2) % 24
		local tail = (step - pos) % 24
		local level = if tail == 0 then 1 elseif tail == 1 then 0.25 else p.glow
		return { Dimmer = { rel = level - 1 } }
	end,
}
