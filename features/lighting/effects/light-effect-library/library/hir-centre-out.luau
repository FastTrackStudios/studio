-- Heart Isn't Ready: per frame, on the tower matrix. Chorus 2's eighths (the artist:
-- "top of Tower one, bottom of Tower one, top of Tower two … reversing that,
-- starting in the center and going out"): eight steps a bar, one half-tower
-- each, quick bumps: top of 2, top of 3, bottom of 2, bottom of 3, then top
-- of 1, top of 4, bottom of 1, bottom of 4. The look stays under it at `floor`.
-- (ring, half): the inner columns' top then bottom halves, then the outer's
local STEPS = { {0, 1, 0}, {0, 1, 1}, {0, 2, 0}, {0, 2, 1}, {1, 1, 0}, {1, 1, 1}, {1, 2, 0}, {1, 2, 1} }

return {
	family = "intensity",
	about = "eighth-note bumps from the centre out: the top and bottom halves of the inner towers, then the outer — from Heart Isn't Ready",
	kind = "continuous",
	weight = "medium",
	tags = { "centre-out", "eighths" },
	song = "Heart Isn't Ready",
	params = { floor = { default = 0.25, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local half = if f.height >= 0.5 then 1 else 2           -- 1 the top half
		local ring = if math.abs(f.side) < 0.6 then 0 else 1     -- 0 the inner columns
		local side = if f.side < 0 then 0 else 1
		local e = ctx.beats * 2
		local step = math.floor(e) % 8 + 1
		local ph = e - math.floor(e)
		local s = STEPS[step]
		local lit = if s[1] == ring and s[2] == half and s[3] == side then math.clamp(1 - ph * 0.9, 0, 1) else 0
		return { Dimmer = { rel = -(1 - p.floor) * (1 - lit) }, ["ColorAdd.White"] = { rel = lit * 0.3 } }
	end,
}
