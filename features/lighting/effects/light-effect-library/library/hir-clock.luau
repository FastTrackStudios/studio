-- Heart Isn't Ready: per frame, on the tower matrix. "Measure 40 with the clock
-- ticking. Left, right … left light, right light" (the artist): tower 1 on the beat,
-- tower 4 on the next, ticking; the middle towers dark.
return {
	family = "intensity",
	about = "the clock ticking: the far-left tower on one beat, the far-right on the next — from Heart Isn't Ready",
	kind = "continuous",
	weight = "light",
	tags = { "tick", "sides" },
	song = "Heart Isn't Ready",
	frame = function(ctx, f, p)
		local left = f.column == 0
		local right = f.column == f.columns - 1
		local beat = math.floor(ctx.beats)
		local ph = ctx.beats - beat
		local on = (left and beat % 2 == 0) or (right and beat % 2 == 1)
		local lit = if on then math.clamp(1 - ph * 1.6, 0, 1) else 0
		return { Dimmer = { rel = lit - 1 } }
	end,
}
