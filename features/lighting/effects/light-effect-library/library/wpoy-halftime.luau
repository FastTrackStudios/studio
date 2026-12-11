-- WORST PART OF YOU: per frame. The towers in Bridge 2 (the artist: "the towers, kind
-- of what it was doing there was actually kind of cool, where it was like
-- slower changes because of the halftime"): one tower at a time takes the
-- light, a change every two beats, eased, while the rest stutters. Rides a look at full.
return {
	family = "intensity",
	about = "the towers changing slowly, halftime: one column at a time takes the light, a change every two beats — from WORST PART OF YOU",
	kind = "continuous",
	weight = "light",
	tags = { "halftime", "towers" },
	song = "WORST PART OF YOU",
	params = { beats = { default = 2, min = 0.5, max = 8 }, low = { default = 0.15, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		-- the columns in turn, evens then odds (1 3 2 4 on four)
		local n = math.max(1, f.columns)
		local evens = math.ceil(n / 2)
		local function nth(i: number): number
			i = i % n
			return if i < evens then i * 2 else (i - evens) * 2 + 1
		end
		local tower = f.column
		local step = math.floor(ctx.beats / p.beats)
		local into = (ctx.beats / p.beats) % 1
		local now = nth(step)
		local before = nth(step - 1)
		local e = math.clamp(into * 3, 0, 1)
		local level = p.low
		if tower == now then level = p.low + (1 - p.low) * e end
		if tower == before then level = math.max(level, 1 - (1 - p.low) * e) end
		return { Dimmer = { rel = level - 1 } }
	end,
}
