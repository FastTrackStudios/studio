-- Hey!: per frame, on the movers. "Big, crazy movers" (the artist, the choruses):
-- each head on its own wide figure over a bar, phases a quarter apart, so the
-- four beams cross and scissor all over the stage and the room; every two
-- bars they slam together onto their aim on the downbeat and fly apart.
return {
	family = "movement",
	about = "the four beams on wide figures a quarter-bar apart, crossing and scissoring; every two bars they slam onto the aim on the downbeat and fly apart — from Hey!",
	kind = "move",
	weight = "heavy",
	tags = { "beams", "chaos" },
	song = "Hey!",
	params = { pan = { default = 70, min = 0, max = 120 }, tilt = { default = 28, min = 0, max = 60 } },
	frame = function(ctx, f, p)
		local bars = ctx.beats / 4
		local k = f.index / math.max(1, f.count)
		local a = 2 * math.pi * (bars + k)
		local into = (ctx.beats % 8) / 8                   -- through the two-bar cycle
		local open = math.clamp(into * 6, 0, 1)            -- shut on the downbeat, wide by a third of a bar
		local side = if k < 0.5 then -1 else 1
		return {
			Pan = { rel = open * (p.pan * math.sin(a) * side) },
			Tilt = { rel = open * (p.tilt * math.sin(2 * a)) },
		}
	end,
}
