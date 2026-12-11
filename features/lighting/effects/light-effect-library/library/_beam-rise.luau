--!strict
-- The beam rise, shared by `beam rise` and the songs' names for it. Per
-- frame, one shot: over `beats` the beams rise from the stage floor to the
-- back of the room, opening out to their own side (`f.side`) and shaking
-- faster as they climb.
return function(o: any)
	return {
		family = "movement",
		about = "a build: the beams rising from the floor to the back of the room over the clip, opening out and shaking faster as they climb — into a chorus",
		kind = "build",
		weight = "medium",
		tags = { "beams", "riser" },
		song = o.song,
		alias = o.alias,
		params = { beats = { default = 8, min = 1, max = 32 } },
		frame = function(ctx, f, p)
			local q = math.clamp(ctx.beats / p.beats, 0, 1)
			local side = if f.side < 0 then -1 else 1
			local shake = q * q * 6 * math.sin(2 * math.pi * ctx.beats * (1 + 3 * q))
			return { Pan = { rel = side * 30 * q + shake }, Tilt = { rel = -35 * (1 - q) + 8 * q } }
		end,
	}
end
