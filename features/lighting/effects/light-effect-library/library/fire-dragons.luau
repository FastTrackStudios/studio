-- Fire: per frame. The dragons' dance (the artist, on Fire: the two heroes going to see
-- the dragons): the beams circle wide in pairs, the two stage-right heads one
-- way and the two stage-left the other, a circle every two bars, crossing in
-- the middle. Rides the position (relative).
return {
	family = "movement",
	about = "the beams circling wide in two pairs turning against each other, a circle every two bars — two dragons dancing over the room",
	kind = "move",
	weight = "heavy",
	tags = { "beams", "circle", "pairs" },
	song = "Fire",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { size = { default = 38, min = 0, max = 90 }, bars = { default = 2, min = 0.5, max = 8 } },
	frame = function(ctx, f, p)
		local dir = if f.x < -0.6 then -1 else 1
		local a = 2 * math.pi * ((ctx.beats / (4 * p.bars)) % 1) * dir + (if f.index % 2 == 0 then 0 else math.pi / 2)
		return { Pan = { rel = p.size * math.cos(a) }, Tilt = { rel = p.size * 0.4 * math.sin(a) } }
	end,
}
