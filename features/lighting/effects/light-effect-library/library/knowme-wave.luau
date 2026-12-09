-- Know Me: per frame. the artist, on the build: "very subtle movements, like the wave
-- effect on the towers, starts to happen. Super subtle stuff, but then it
-- builds into the outro." A wave travelling across the four towers and up
-- them. `grow` beats: the wave starts flat and deepens to `depth` over them
-- (0: at full depth at once). Rides a look at full (relative): `scale` is the
-- level meant.
return {
	family = "intensity",
	about = "a wave travelling across the towers and up them, able to start flat and grow over the clip — the build into the outro",
	kind = "continuous",
	weight = "medium",
	tags = { "wave", "towers" },
	song = "Know Me",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = {
		bars = { default = 2, min = 0.25, max = 8 },
		depth = { default = 0.6, min = 0, max = 1 },
		grow = { default = 0, min = 0, max = 128 },
		scale = { default = 1, min = 0, max = 1 },
	},
	frame = function(ctx, f, p)
		local h = math.clamp((f.z - 0.45) / 1.08, 0, 1)
		local depth = p.depth
		if p.grow > 0 then depth = p.depth * math.clamp(ctx.beats / p.grow, 0, 1) end
		local phase = ctx.beats / (4 * p.bars) - 0.25 * (f.x + 4) - 0.5 * h
		local wave = 0.5 + 0.5 * math.sin(2 * math.pi * phase)
		return { Dimmer = { rel = p.scale * ((1 - depth) + depth * wave) - 1 } }
	end,
}
