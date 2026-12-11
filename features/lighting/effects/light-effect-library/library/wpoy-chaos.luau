-- WORST PART OF YOU: per frame. Bridge 2 (the artist: "go dummy … crazy movers going
-- all over the place"): every beam jumping to a new place on every beat and
-- gliding hard into it, no two heads alike. Rides the position (relative).
local function seed(x: number): number return (math.sin(x * 51.13) * 43758.5453) % 1 end

return {
	family = "movement",
	about = "every beam jumping to a new place every beat, no two alike — movers going all over the place",
	kind = "move",
	weight = "heavy",
	tags = { "beams", "chaos" },
	song = "WORST PART OF YOU",
	params = { size = { default = 60, min = 0, max = 90 }, per_beat = { default = 1, min = 0.25, max = 4 } },
	frame = function(ctx, f, p)
		local pos = ctx.beats * p.per_beat
		local step = math.floor(pos)
		local into = math.clamp((pos % 1) * 3, 0, 1)                  -- there in a third of the step
		local function at(n: number) return seed(n * 7 + f.chan * 3) * 2 - 1, seed(n * 11 + f.chan * 5) * 2 - 1 end
		local p0, t0 = at(step - 1)
		local p1, t1 = at(step)
		local e = 1 - (1 - into) ^ 3
		return { Pan = { rel = p.size * (p0 + (p1 - p0) * e) }, Tilt = { rel = p.size * 0.5 * (t0 + (t1 - t0) * e) } }
	end,
}
