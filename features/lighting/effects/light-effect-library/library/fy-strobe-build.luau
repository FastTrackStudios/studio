-- For You: per frame. "Build almost like the only strobi moment, like
-- building into this bridge" (the artist, the end of the second chorus): flashing on
-- the quarters at the start of the clip and speeding up to thirty-seconds by
-- its end (`beats` long), whitening as it goes, everything at full.
return {
	family = "intensity",
	about = "a strobe that speeds up from quarters to thirty-seconds over the clip, whitening as it goes — the build into the bridge",
	kind = "build",
	weight = "heavy",
	tags = { "strobe", "riser" },
	song = "For You",
	params = { beats = { default = 8, min = 1, max = 32 } },
	frame = function(ctx, f, p)
		local u = math.clamp(ctx.beats / p.beats, 0, 1)
		-- the phase of a flash rate rising from 1 to 8 a beat: the integral of 1 + 7u^2
		local b = ctx.beats
		local phase = b + 7 * (b ^ 3) / (3 * p.beats ^ 2)
		local on = (phase % 1) < 0.35
		return {
			Dimmer = { rel = if on then 0 else -1 },
			["ColorAdd.White"] = { rel = if on then u else 0 },
		}
	end,
}
