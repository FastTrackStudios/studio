-- Figure It Out: per frame. Verse 1, no drums: the guitar riff and the voice
-- answer each other every two bars, and so do the two halves of the
-- towers: stage right glows for the riff's two bars, stage left for the
-- answer, crossing over a beat. `offset`: the beat (mod 16) the riff's two bars start on.
return {
	family = "intensity",
	about = "the two halves of the towers answering each other every two bars, crossing over a beat — call and response, no drums",
	kind = "continuous",
	weight = "medium",
	tags = { "sides", "call-response" },
	song = "Figure It Out",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { offset = { default = 0, min = 0, max = 15 }, low = { default = 0.1, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local pos = (ctx.beats - p.offset) % 16                  -- 0..8 the riff's two bars, 8..16 the answer
		local right = if pos < 8 then math.min(1, (pos + 0.5) / 0.5, (8.5 - pos) / 1) else math.clamp((pos - 15.5) / 0.5, 0, 1)
		local left = if pos >= 8 then math.min(1, (pos - 7.5) / 0.5, (16.5 - pos) / 1) else math.clamp((0.5 - pos) / 1, 0, 1)
		local mine = if f.x < -0.6 then right else left
		local level = p.low + (1 - p.low) * mine
		return { Dimmer = { rel = level - 1 } }
	end,
}
