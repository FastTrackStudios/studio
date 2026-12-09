-- Not Too Much Longer: per frame, one shot. The build into a chorus: over `beats`
-- the beams rise from the stage floor to the back of the room, opening out
-- and shaking faster as they climb.
return {
	family = "movement",
	about = "a build: the beams rising from the floor to the back of the room over the clip, opening out and shaking faster as they climb — from Not Too Much Longer",
	kind = "build",
	weight = "medium",
	tags = { "beams", "riser" },
	song = "Not Too Much Longer",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { beats = { default = 8, min = 1, max = 32 } },
	frame = function(ctx, f, p)
		local q = math.clamp(ctx.beats / p.beats, 0, 1)
		local side = if f.x < -0.6 then -1 else 1
		local shake = q * q * 6 * math.sin(2 * math.pi * ctx.beats * (1 + 3 * q))
		return { Pan = { rel = side * 30 * q + shake }, Tilt = { rel = -35 * (1 - q) + 8 * q } }
	end,
}
