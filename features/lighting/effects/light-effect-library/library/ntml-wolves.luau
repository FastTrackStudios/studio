-- Not Too Much Longer: per frame. "Two wolves": the beams in two packs, the
-- stage-left pair and the stage-right pair, circling each other and lunging
-- in on every other beat, each pack the other's mirror. Rides the position.
return {
	family = "movement",
	about = "two packs of beams circling and lunging at each other on every other beat, mirrored — the two wolves",
	kind = "move",
	weight = "heavy",
	tags = { "beams", "pairs", "chaos" },
	song = "Not Too Much Longer",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { size = { default = 35, min = 0, max = 90 }, bars = { default = 1, min = 0.25, max = 8 } },
	frame = function(ctx, f, p)
		local side = if f.x < -0.6 then -1 else 1
		local a = 2 * math.pi * ((ctx.beats / (4 * p.bars)) % 1) + (if f.index % 2 == 0 then 0 else math.pi)
		local lunge = math.clamp(1 - ((ctx.beats % 2) * 1.5), 0, 1) ^ 2
		return {
			Pan = { rel = side * p.size * (0.6 * math.cos(a) - 0.5 * lunge) },
			Tilt = { rel = p.size * 0.35 * math.sin(a) - 10 * lunge },
		}
	end,
}
