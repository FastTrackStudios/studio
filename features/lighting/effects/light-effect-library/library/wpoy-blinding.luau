-- WORST PART OF YOU: per frame, one shot. The end (the artist: "a big blinding, I
-- want the audience to go, ah"): everything at full on the hit, held for a
-- beat, then a long fall to black with a last shimmer. Rides a look at full.
return {
	family = "one-shot",
	about = "everything at full on the last hit, held a beat, then falling slowly to black — from WORST PART OF YOU",
	kind = "ending",
	weight = "heavy",
	tags = { "final", "blast", "white" },
	song = "WORST PART OF YOU",
	params = { beats = { default = 8, min = 1, max = 32 }, hold = { default = 1, min = 0, max = 8 } },
	frame = function(ctx, f, p)
		local t = ctx.beats - p.hold
		local level = if t <= 0 then 1 else math.clamp(1 - t / (p.beats - p.hold), 0, 1) ^ 2
		return { Dimmer = { rel = level - 1 } }
	end,
}
