-- Heart Isn't Ready: per frame. The build into the guitar solo (the artist): "all
-- lights are flashing almost all the way on, but … turn all the way off on the
-- 8th notes … the 2nd half of it, it starts to speed up and look jittery until
-- it's flashing so fast … it almost looks solid". Eighths for the first half
-- of the clip (`beats` long), then speeding up to thirty-seconds with the off
-- time shrinking to nothing at the end.
return {
	family = "intensity",
	about = "flashing on the eighths, then speeding up and jittering until it reads as solid — the build into the solo",
	kind = "build",
	weight = "heavy",
	tags = { "riser", "eighths", "strobe" },
	song = "Heart Isn't Ready",
	params = { beats = { default = 16, min = 2, max = 32 } },
	frame = function(ctx, f, p)
		local b = ctx.beats
		local half = p.beats / 2
		local phase, duty
		if b < half then
			phase, duty = b * 2, 0.5
		else
			local u = (b - half) / half                       -- 0..1 through the second half
			phase = half * 2 + (b - half) * 2 + 3 * (b - half) * u  -- rate 2 -> 8 a beat
			duty = 0.5 + 0.5 * u
		end
		local on = (phase % 1) < duty
		return { Dimmer = { rel = if on then 0 else -1 }, ["ColorAdd.White"] = { rel = if on then 0.4 else 0 } }
	end,
}
