-- WORST PART OF YOU: per frame, one shot. the artist's measure 111: "a subdrop-style
-- mover sweep": the beams start high over the back of the room and fall
-- slowly to the stage over `beats`, fanning in as they go, like a sub
-- dropping. Rides the position (relative).
return {
	family = "movement",
	about = "the beams falling from high over the room down to the stage over the clip, fanning in — a sub drop",
	kind = "hit",
	weight = "medium",
	tags = { "beams", "drop", "subdrop" },
	song = "WORST PART OF YOU",
	params = { beats = { default = 8, min = 1, max = 32 }, drop = { default = 70, min = 0, max = 120 } },
	frame = function(ctx, f, p)
		local q = math.clamp(ctx.beats / p.beats, 0, 1)
		local e = q * q * (3 - 2 * q)
		local side = if f.side < 0 then -1 else 1
		return { Tilt = { rel = -p.drop * (1 - e) + 10 * e }, Pan = { rel = side * 35 * (1 - e) } }
	end,
}
