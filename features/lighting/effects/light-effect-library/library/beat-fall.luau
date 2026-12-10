-- a bright band falling from the top of each group to the bottom on every beat, dark around it — riffs and fills that hammer down
return {
	family = "intensity",
	about = "a bright band falling from the top of each group to the bottom on every beat, dark around it — riffs and fills that hammer down",
	kind = "continuous",
	weight = "heavy",
	tags = { "fall", "beat", "riff" },
	params = { beats = { default = 1, min = 0.25, max = 4 }, width = { default = 0.35, min = 0.1, max = 1 } },
	frame = function(ctx, f, p)
		local ph = (ctx.beats / p.beats) % 1
		local d = math.abs((1 - f.height) - ph)
		return { Dimmer = { rel = math.clamp(1 - d / p.width, 0, 1) - 1 } }
	end,
}
