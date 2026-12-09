-- Sad But True: per frame. The Metallica strobe, in time: a white flash on
-- every sixteenth (or every `div`th of a beat), 40 ms long, the whole group
-- together; between the flashes the look shows dark. The tempo map moves
-- in this song, and so does the strobe: it is locked to the beat, not a clock.
return {
	family = "intensity",
	about = "a white strobe locked to the beat (sixteenths by default), 40 ms flashes — big strobing that stays in time with a moving tempo",
	kind = "fill",
	weight = "heavy",
	tags = { "strobe", "white" },
	song = "Sad But True",
	params = { div = { default = 4, min = 1, max = 8 }, flash = { default = 0.04, min = 0.02, max = 0.1 }, floor = { default = 0.05, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local pos = ctx.beats * p.div
		local since = (pos - math.floor(pos)) * 60 / (ctx.tempo * p.div)
		local on = since < p.flash
		local w = if on then 1 else 0
		return {
			Dimmer = { rel = (if on then 1 else p.floor) - 1 },
			["ColorAdd.White"] = { rel = w },
			["ColorAdd.Green"] = { rel = w },
			["ColorAdd.Blue"] = { rel = w },
		}
	end,
}
