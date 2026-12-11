-- Better Strangers: per frame. The guitar solo's "white strobes … not
-- necessarily having white anywhere else": white flashes on the eighths
-- (`div` per beat), 40 ms each, locked to the beat; a drum hit doubles the
-- flash's length, so the strobe also follows the hits.
return {
	family = "intensity",
	about = "white strobe on the eighths locked to the beat, each flash longer on a drum hit — the one white moment of a blue song",
	kind = "fill",
	weight = "heavy",
	tags = { "strobe", "white" },
	song = "Better Strangers",
	params = { div = { default = 2, min = 1, max = 8 }, flash = { default = 0.04, min = 0.02, max = 0.1 }, floor = { default = 0, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local pos = ctx.beats * p.div
		local since = (pos - math.floor(pos)) * 60 / (ctx.tempo * p.div)
		local len = p.flash
		local hits = ctx.hits
		if hits and ((hits.snare and (hits.snare.level or 0) > 0.7) or (hits.kick and (hits.kick.level or 0) > 0.7)) then
			len = p.flash * 2
		end
		local w = if since < len then 1 else 0
		return {
			Dimmer = { rel = (if w > 0 then 1 else p.floor) - 1 },
			["ColorAdd.White"] = { rel = w },
			["ColorAdd.Red"] = { rel = w },
			["ColorAdd.Green"] = { rel = w },
			["ColorAdd.Blue"] = { rel = w },
		}
	end,
}
