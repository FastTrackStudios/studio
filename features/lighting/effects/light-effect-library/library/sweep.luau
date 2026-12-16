-- a white band sweeping the rig from stage left to right every bar, the look dimmed under it while it passes — fills between phrases, held as long as the fill is
return {
	family = "strip",
	about = "a white band sweeping the rig from stage left to right every bar, the look dimmed under it while it passes — fills between phrases, held as long as the fill is",
	kind = "fill",
	weight = "medium",
	tags = { "fill", "sweep", "white", "chase" },
	params = {
		bars = { default = 1, min = 0.25, max = 4, about = "how long one sweep takes" },
		width = { default = 0.3, min = 0.05, max = 1, about = "how wide the band is, across the rig" },
		depth = { default = 0.5, min = 0, max = 1, about = "how far the rest dims while it passes" },
	},
	frame = function(ctx, f, p)
		local t = (ctx.beats / (4 * p.bars)) % 1
		local x = (f.side + 1) / 2
		local lit = math.clamp(1 - math.abs(x - t) / p.width, 0, 1)
		return {
			Dimmer = { rel = lit - p.depth * (1 - lit) },
			["ColorAdd.White"] = { rel = lit * 0.8 },
		}
	end,
}
