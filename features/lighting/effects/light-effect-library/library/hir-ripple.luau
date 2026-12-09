-- Heart Isn't Ready: per frame, on the floor strips. "Some form of like a wave
-- movement … something that will like look like my face is like rippling a
-- little bit" (the artist, Verse 1): soft waves running along the downstage edge,
-- whitening at their crests, under the red look; `depth` sets how far it dips.
return {
	family = "intensity",
	about = "soft waves running along the floor, whitening at the crests — light rippling on the singer's face",
	kind = "continuous",
	weight = "light",
	tags = { "ripple", "floor", "wave" },
	song = "Heart Isn't Ready",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { depth = { default = 0.5, min = 0, max = 1 }, bars = { default = 2, min = 0.5, max = 8 } },
	frame = function(ctx, f, p)
		local x = (f.x + 3.6) / 7.2
		local s = 0.5 + 0.5 * math.sin(2 * math.pi * (x * 2 - ctx.beats / (4 * p.bars)))
		return { Dimmer = { rel = -p.depth * (1 - s) }, ["ColorAdd.White"] = { rel = math.max(0, s - 0.75) * 1.2 } }
	end,
}
