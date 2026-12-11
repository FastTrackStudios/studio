-- DTLA Cinematic Intro: per frame. Pulsing with the bass: a hard push on
-- every beat that sags before the next, on the beat grid, as hard as the
-- bass's low end (`ctx.audio.low`) when the show feeds it. Rides the look.
return {
	family = "intensity",
	about = "a push on every beat that sags before the next — pulsing with the bass (as hard as the low end once the song is analysed)",
	kind = "continuous",
	weight = "medium",
	tags = { "bass", "pump", "beat" },
	song = "DTLA Cinematic Intro",
	params = { floor = { default = 0.3, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		-- the push is always on the beat; the low end (`ctx.audio.low`, once the
		-- song is analysed) sets how hard, so a thin passage pumps gently
		local push = (1 - ctx.beat_phase) ^ 2.2
		local a = ctx.audio
		if a and (a.level or 0) > 0 then push *= 0.45 + 0.55 * math.clamp((a.low or 0) * 1.4, 0, 1) end
		return { Dimmer = { rel = (p.floor + (1 - p.floor) * push) - 1 } }
	end,
}
