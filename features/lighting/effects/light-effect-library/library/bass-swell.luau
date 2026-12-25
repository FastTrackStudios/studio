-- the groups breathing with the low end, lifted from a floor by the bass and kick (a swell on each downbeat until the show feeds it audio) — a heavy bass felt on the rig

return {
	family = "intensity",
	about = "the groups breathing with the low end, lifted from a floor by the bass and kick (a swell on each downbeat until the show feeds it audio) — a heavy bass felt on the rig",
	kind = "continuous",
	weight = "light",
	tags = { "bass", "breathe", "swell-bass" },
	params = { floor = { default = 0.25, min = 0, max = 1 }, gain = { default = 1.6, min = 0, max = 4 } },
	frame = function(ctx, f, p)
		local audio = ctx.audio or {}
		-- a song that was listened to has its tracks' levels, silent or not
		local heard = (audio.level or 0) > 0 or (audio.tracks ~= nil and next(audio.tracks) ~= nil)
		local low
		if heard then
			low = (audio.low or 0) * p.gain
		else
			low = (1 - ctx.bar_phase) ^ 2
		end
		return { Dimmer = { rel = math.clamp(p.floor + low, 0, 1) - 1 } }
	end,
}
