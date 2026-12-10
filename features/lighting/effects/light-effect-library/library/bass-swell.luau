-- the groups breathing with the low end, lifted from a floor by the bass and kick (a swell on each downbeat until the show feeds it audio) — a heavy bass felt on the rig
local heard = { audio = false }

return {
	family = "intensity",
	about = "the groups breathing with the low end, lifted from a floor by the bass and kick (a swell on each downbeat until the show feeds it audio) — a heavy bass felt on the rig",
	kind = "continuous",
	weight = "light",
	tags = { "bass", "breathe", "swell-bass" },
	params = { floor = { default = 0.25, min = 0, max = 1 }, gain = { default = 1.6, min = 0, max = 4 } },
	frame = function(ctx, f, p)
		local audio = ctx.audio or {}
		if (audio.level or 0) > 0 then heard.audio = true end
		local low
		if heard.audio then
			low = (audio.low or 0) * p.gain
		else
			low = (1 - ctx.bar_phase) ^ 2
		end
		return { Dimmer = { rel = math.clamp(p.floor + low, 0, 1) - 1 } }
	end,
}
