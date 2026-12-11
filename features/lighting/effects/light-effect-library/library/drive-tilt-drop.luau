-- Drive To LA: per frame, one-shot. Verse 2's first beat: the beams falling
-- from the top to the bottom in one beat, white, while everything else is
-- cut ("just the movers, like, quick, little from top to bottom … for that
-- duration of a single beat"). Relative to the position under it.
return {
	family = "movement",
	about = "the beams dropping from the top to the bottom in a single beat — a cut",
	kind = "hit",
	weight = "medium",
	tags = { "beams", "tilt", "drop", "mover-pop" },
	song = "Drive To LA",
	params = { span = { default = 110, min = 10, max = 180 } },
	frame = function(ctx, f, p)
		local t = math.clamp(ctx.beats, 0, 1)
		return { Tilt = { rel = -p.span / 2 + p.span * t }, Dimmer = { rel = if t < 0.95 then 0 else -1 } }
	end,
}
