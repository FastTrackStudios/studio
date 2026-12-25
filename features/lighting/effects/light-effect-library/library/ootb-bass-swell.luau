-- Out Of The Black: per frame, audio-reactive. The back wall breathes with
-- the low end: the bass and kick lift it from a quarter of its look.
--
-- In a song nothing was listened to (`ctx.audio`), it breathes with the bar
-- instead: up on the downbeat, settling by beat 4.

return {
	family = "intensity",
	about = "the back wall breathing with the low end, lifted from a quarter of its look by the bass and kick (with the bar until the show feeds it audio) — the fuzz bass felt on the wall",
	kind = "continuous",
	weight = "light",
	tags = { "bass", "breathe", "back" },
	song = "Out Of The Black",
	params = { floor = { default = 0.25, min = 0, max = 1 }, gain = { default = 1.6, min = 0, max = 4 } },
	frame = function(ctx, f, p)
		local audio = ctx.audio or {}
		-- a song that was listened to has its tracks' levels, silent or not
		local heard = (audio.level or 0) > 0 or (audio.tracks ~= nil and next(audio.tracks) ~= nil)
		local low
		if heard then
			low = (audio.low or 0) * p.gain
		else
			low = (1 - ctx.bar_phase) ^ 2                          -- a swell on each downbeat
		end
		local level = math.clamp(p.floor + low, 0, 1)
		return { Dimmer = { rel = level - 1 } }
	end,
}
