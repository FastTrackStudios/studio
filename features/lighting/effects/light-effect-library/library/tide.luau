-- a soft wave rolling across the groups by side and up them by height, one swell every few bars, the crest lifting on the kick — ballads and wide choruses
local function hit(ctx, piece: string): number?
	local h = ctx.hits and ctx.hits[piece]
	if type(h) == "table" then return h.level or 0 end
	if type(h) == "number" then return h end
	return nil
end

return {
	family = "intensity",
	about = "a soft wave rolling across the groups by side and up them by height, one swell every few bars, the crest lifting on the kick — ballads and wide choruses",
	kind = "continuous",
	weight = "light",
	tags = { "wave", "tide", "kick", "back" },
	params = { bars = { default = 2, min = 0.25, max = 8 }, depth = { default = 0.6, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local phase = ctx.beats / (4 * p.bars) - 0.8 * f.height - 0.5 * (f.side + 1)
		local wave = (0.5 + 0.5 * math.sin(2 * math.pi * phase)) ^ 1.5
		local kick = hit(ctx, "kick") or 0
		local level = math.clamp((1 - p.depth) + p.depth * wave + 0.25 * kick * wave, 0, 1)
		return { Dimmer = { rel = level - 1 } }
	end,
}
