-- DTLA Cinematic Intro: per frame, one-shot. A chord landing: the light
-- blooms in a quarter of a beat and dies away over three beats, so a clip
-- placed on each "da, da, da" of the leads lights the chord and lets go.
-- Rides the look's level (relative).
return {
	family = "one-shot",
	about = "the light blooming in a quarter beat and dying over three — one chord of the leads, placed on it",
	kind = "hit",
	weight = "light",
	tags = { "bloom", "chord", "swell" },
	song = "DTLA Cinematic Intro",
	params = { decay = { default = 3, min = 0.5, max = 8 } },
	frame = function(ctx, f, p)
		local b = ctx.beats
		local env = if b < 0.25 then b / 0.25 else math.clamp(1 - (b - 0.25) / p.decay, 0, 1) ^ 1.6
		return { Dimmer = { rel = env - 1 } }
	end,
}
