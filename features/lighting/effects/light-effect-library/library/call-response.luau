-- the two sides of each group answering each other every two bars, crossing over a beat — a call and response between instruments, a riff and its answer
return {
	family = "intensity",
	about = "the two sides of each group answering each other every two bars, crossing over a beat — a call and response between instruments, a riff and its answer",
	kind = "fill",
	weight = "light",
	tags = { "call-response", "sides", "answer" },
	params = { bars = { default = 2, min = 0.5, max = 8 }, low = { default = 0.1, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local span = 4 * p.bars
		local pos = ctx.beats % (2 * span)
		local right = if pos < span then math.min(1, (pos + 0.5) / 0.5, (span + 0.5 - pos) / 1) else math.clamp((pos - 2 * span + 0.5) / 0.5, 0, 1)
		local left = if pos >= span then math.min(1, (pos - span + 0.5) / 0.5, (2 * span + 0.5 - pos) / 1) else math.clamp((0.5 - pos) / 1, 0, 1)
		local mine = if f.side < 0 then right else left
		return { Dimmer = { rel = p.low + (1 - p.low) * mine - 1 } }
	end,
}
