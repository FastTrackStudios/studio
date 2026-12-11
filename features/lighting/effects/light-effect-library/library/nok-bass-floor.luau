-- No One Knows: per frame. The bass breaks: a push on every beat from a
-- glow, as hard as the bass's low end (`ctx.audio.low`, once the song is
-- analysed). Relative.
return {
	family = "intensity",
	about = "a push on every beat from a glow, as hard as the bass's low end (ctx.audio.low) — a bass break",
	kind = "continuous",
	weight = "medium",
	tags = { "bass", "pump", "floor" },
	song = "No One Knows",
	params = { floor = { default = 0.15, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local push = math.clamp(1 - (ctx.beats % 1) * 1.6, 0, 1)    -- the bass's notes, on the beat
		local a = ctx.audio
		if a and (a.level or 0) > 0 then push *= 0.5 + 0.5 * math.clamp((a.low or 0) * 2, 0, 1) end
		return { Dimmer = { rel = (p.floor + (1 - p.floor) * push) - 1 } }
	end,
}
