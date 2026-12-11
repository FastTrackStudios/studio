-- Figure It Out: per frame. Band IN, "crazy strobe": a white strobe on the
-- outro riff's sixteenths (. k s . | k k s . | k k s . | k k s k, every
-- bar), each hit a 30 ms full-white flash on a different quarter of the
-- fixtures, so the stage stutters with the riff and never just blinks.
local HIT = { [1] = 1, [2] = 1, [4] = 1, [5] = 1, [6] = 1, [8] = 1, [9] = 1, [10] = 1, [12] = 1, [13] = 1, [14] = 1, [15] = 1 }
local function scatter(i: number, s: number): number   -- which quarter a cell is in for hit s
	return (i * 7 + s * 3) % 4
end

return {
	family = "intensity",
	about = "white strobe flashes on the outro riff's sixteenths, each hit on a different quarter of the fixtures — Band IN going crazy, in time",
	kind = "fill",
	weight = "heavy",
	tags = { "strobe", "white", "sixteenths" },
	song = "Figure It Out",
	params = { flash = { default = 0.05, min = 0.02, max = 0.12 }, floor = { default = 0.15, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local pos = (ctx.beats % 4) * 4
		local s = math.floor(pos)
		local since = (pos - s) * 60 / (ctx.tempo * 4)           -- seconds since this sixteenth
		local on = HIT[s] and since < p.flash and scatter(f.index, s) < 2
		local level = if on then 1 else p.floor
		local w = if on then 1 else 0
		return {
			Dimmer = { rel = level - 1 },
			["ColorAdd.White"] = { rel = w },
			["ColorAdd.Green"] = { rel = w },
			["ColorAdd.Blue"] = { rel = w },
		}
	end,
}
