-- DTLA Cinematic Intro: per frame. A white strobe on the sixteenths (about
-- ten flashes a second at 160), every fixture together: the band coming in
-- for the first time (bar 67). Black between flashes; white over the look.
return {
	family = "intensity",
	about = "a hard white strobe on the sixteenths, every fixture together — the band in for the first time",
	kind = "fill",
	weight = "heavy",
	tags = { "strobe", "white" },
	song = "DTLA Cinematic Intro",
	params = { per_beat = { default = 4, min = 1, max = 8 } },
	frame = function(ctx, f, p)
		local on = if (ctx.beats * p.per_beat) % 1 < 0.4 then 1 else 0
		return {
			Dimmer = on,
			["ColorAdd.White"] = on,
		}
	end,
}
