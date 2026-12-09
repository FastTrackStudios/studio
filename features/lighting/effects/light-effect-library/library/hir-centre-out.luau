-- Heart Isn't Ready: per frame, on the tower matrix. Chorus 2's eighths (the artist:
-- "top of Tower one, bottom of Tower one, top of Tower two … reversing that,
-- starting in the center and going out"): eight steps a bar, one half-tower
-- each, quick bumps: top of 2, top of 3, bottom of 2, bottom of 3, then top
-- of 1, top of 4, bottom of 1, bottom of 4. The look stays under it at `floor`.
local STEPS = { {2, 1}, {3, 1}, {2, 2}, {3, 2}, {1, 1}, {4, 1}, {1, 2}, {4, 2} }

return {
	family = "intensity",
	about = "eighth-note bumps from the centre out: the top and bottom halves of the inner towers, then the outer — from Heart Isn't Ready",
	kind = "continuous",
	weight = "medium",
	tags = { "centre-out", "eighths" },
	song = "Heart Isn't Ready",
	not_portable = "picks lamps by room138 group names (Tower 1–4, Tower Row n)",
	params = { floor = { default = 0.25, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local t, r = 0, 0
		for i = 1, 4 do if f.groups["Tower " .. i] then t = i end end
		for i = 1, 6 do if f.groups["Tower Row " .. i] then r = i end end
		local half = if r <= 3 then 1 else 2
		local e = ctx.beats * 2
		local step = math.floor(e) % 8 + 1
		local ph = e - math.floor(e)
		local s = STEPS[step]
		local lit = if s[1] == t and s[2] == half then math.clamp(1 - ph * 0.9, 0, 1) else 0
		return { Dimmer = { rel = -(1 - p.floor) * (1 - lit) }, ["ColorAdd.White"] = { rel = lit * 0.3 } }
	end,
}
