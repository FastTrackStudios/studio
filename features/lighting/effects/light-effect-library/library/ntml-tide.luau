-- Not Too Much Longer: per frame. The tide: a soft wave rolling up every
-- tower and across the four of them, one swell every `bars`, the crest a
-- little brighter on the kick. the artist: "that light, sea-foam, greenish vibe".
-- Rides a look at full (relative, added): `scale` is how bright the sea gets,
-- `depth` how far the troughs fall below it.
local function hit(ctx, piece: string): number?
	local h = ctx.hits and ctx.hits[piece]
	if type(h) == "table" then return h.level or 0 end
	if type(h) == "number" then return h end
	return nil
end

return {
	family = "intensity",
	about = "a soft sea-foam swell rolling up every tower and across the four, one wave every few bars, the crest lifting on the kick — from Not Too Much Longer",
	kind = "continuous",
	weight = "light",
	tags = { "wave", "towers", "kick" },
	song = "Not Too Much Longer",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { bars = { default = 2, min = 0.25, max = 8 }, depth = { default = 0.6, min = 0, max = 1 }, scale = { default = 1, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local h = math.clamp((f.z - 0.45) / 1.08, 0, 1)
		local phase = ctx.beats / (4 * p.bars) - 0.8 * h - 0.15 * (f.x + 4)
		local wave = (0.5 + 0.5 * math.sin(2 * math.pi * phase)) ^ 1.5
		local kick = hit(ctx, "kick") or 0
		local level = math.clamp((1 - p.depth) + p.depth * wave + 0.25 * kick * wave, 0, 1)
		return { Dimmer = { rel = p.scale * level - 1 } }
	end,
}
