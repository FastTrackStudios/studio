-- For You: per frame, on the tower matrix. "Some sparkles style stuff going
-- behind us" (the artist, the silhouette): the towers kept low and warm, with lamps
-- twinkling up to bright gold-white one at a time in a scattered order, soft
-- in and out, several a beat.
local function scatter(chan: number, k: number): number
	local v = math.sin(chan * 12.9898 + k * 4.1414) * 43758.5453
	return v - math.floor(v)
end

return {
	family = "intensity",
	about = "low warm towers with lamps twinkling up to gold-white one at a time in a scattered order, soft in and out — from For You",
	kind = "continuous",
	weight = "light",
	tags = { "ember", "sparkle", "glimmer" },
	song = "For You",
	params = { rate = { default = 0.5, min = 0.1, max = 4 }, low = { default = 0.2, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local t = ctx.beats * p.rate + scatter(f.chan, 1)   -- each lamp its own phase
		local cycle = math.floor(t)
		local ph = t - cycle
		local on = scatter(f.chan, cycle + 2) < 0.35       -- about a third of the cycles twinkle
		local w = if on then math.sin(math.pi * ph) ^ 2 else 0
		return {
			Dimmer = { rel = -(1 - p.low) * (1 - w) },
			["ColorAdd.White"] = { rel = w * 0.6 },
			["ColorAdd.Green"] = { rel = w * 0.3 },
		}
	end,
}
