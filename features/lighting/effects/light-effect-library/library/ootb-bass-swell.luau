-- Out Of The Black: per frame, audio-reactive. The back wall breathes with
-- the low end: the bass and kick lift it from a quarter of its look.
--
-- Until the show feeds this effect audio (`ctx.audio`), it breathes with the
-- bar instead: up on the downbeat, settling by beat 4.
local heard = { audio = false }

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
		if (audio.level or 0) > 0 then heard.audio = true end
		local low
		if heard.audio then
			low = (audio.low or 0) * p.gain
		else
			low = (1 - ctx.bar_phase) ^ 2                          -- a swell on each downbeat
		end
		local level = math.clamp(p.floor + low, 0, 1)
		return { Dimmer = { rel = level - 1 } }
	end,
}
