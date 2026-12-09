-- Drive To LA: per frame, one-shot. The beams sinking: from high on the back
-- wall down onto the room over the clip ("nothing too crazy for that
-- pre-chorus, but just kind of like the movers going down"). Relative to
-- the position under it.
return {
	family = "movement",
	about = "the beams sinking slowly from high to low over the clip — a pre-chorus",
	kind = "build",
	weight = "light",
	tags = { "beams", "tilt" },
	song = "Drive To LA",
	params = { beats = { default = 32, min = 1, max = 64 }, from = { default = -45, min = -90, max = 90 }, to = { default = 25, min = -90, max = 90 } },
	frame = function(ctx, f, p)
		local t = math.clamp(ctx.beats / p.beats, 0, 1)
		local e = t * t * (3 - 2 * t)
		return { Tilt = { rel = p.from + (p.to - p.from) * e } }
	end,
}
