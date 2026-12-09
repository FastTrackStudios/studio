-- Heart Isn't Ready: per frame, on the tower matrix. "Like a diagonal wave type
-- thing. From the bottom left to the top right. But like super subtle? And
-- then as soon as … the drums come in, that can be more accentuated" (the artist):
-- a band of light moving diagonally up and across the four towers, `bars` a
-- pass; `depth` 0.3 is the subtle verse, 0.8 the accentuated one.
return {
	family = "intensity",
	about = "a band of light moving diagonally from bottom left to top right across the towers; depth sets subtle or accentuated — from Heart Isn't Ready",
	kind = "continuous",
	weight = "light",
	tags = { "diagonal", "wave", "towers" },
	song = "Heart Isn't Ready",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { depth = { default = 0.3, min = 0, max = 1 }, bars = { default = 2, min = 0.5, max = 8 } },
	frame = function(ctx, f, p)
		local h = math.clamp((f.z - 0.5) / 1.0, 0, 1)
		local x = (f.x + 3.6) / 7.2
		local d = (x + h) / 2                                  -- 0 bottom left .. 1 top right
		local ph = (ctx.beats / (4 * p.bars) - d) % 1
		local s = 0.5 + 0.5 * math.cos(2 * math.pi * ph)
		return { Dimmer = { rel = -p.depth * (1 - s) } }
	end,
}
