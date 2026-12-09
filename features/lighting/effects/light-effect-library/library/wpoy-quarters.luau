-- WORST PART OF YOU: per frame. The chorus (the artist: "hit the quarters on the
-- chorus"): every quarter note a hit from a floor, the towers taking turns
-- left to right on each beat of the bar. Rides a look at full (relative).
return {
	family = "intensity",
	about = "every quarter a hit from a floor, the towers taking turns across the stage, one a beat — from WORST PART OF YOU",
	kind = "continuous",
	weight = "medium",
	tags = { "quarters", "towers" },
	song = "WORST PART OF YOU",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { floor = { default = 0.45, min = 0, max = 1 }, scale = { default = 1, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local into = ctx.beats % 1
		local beat = math.floor(ctx.beats) % 4
		local tower = math.clamp(math.floor((f.x + 4.2) / 1.8), 0, 3)   -- 0..3 left to right
		local env = math.clamp(1 - into * 1.8, 0, 1) ^ 1.5
		local mine = if tower == beat then 1 else 0.7
		local level = p.floor + (1 - p.floor) * env * mine
		return { Dimmer = { rel = p.scale * level - 1 } }
	end,
}
