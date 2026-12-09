-- Not Too Much Longer: per frame. Sea foam on the bars and the floor: every
-- cell glinting on its own, a few at a time, over a low glow; the snare
-- whitens what it catches. Rides a look at full (relative).
local function seed(x: number): number return (math.sin(x * 91.7) * 43758.5453) % 1 end
local function hit(ctx, piece: string): number?
	local h = ctx.hits and ctx.hits[piece]
	if type(h) == "table" then return h.level or 0 end
	if type(h) == "number" then return h end
	return nil
end

return {
	family = "intensity",
	about = "sea foam: cells glinting on their own over a low glow, the snare whitening them — from Not Too Much Longer",
	kind = "continuous",
	weight = "light",
	tags = { "sparkle", "glimmer", "snare" },
	song = "Not Too Much Longer",
	params = { glow = { default = 0.35, min = 0, max = 1 }, rate = { default = 2, min = 0.25, max = 8 }, scale = { default = 1, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local step = math.floor(ctx.beats * p.rate)
		local s = seed(f.chan * 13 + step)
		local into = (ctx.beats * p.rate) % 1
		local glint = if s > 0.65 then (if into < 0.5 then 1 else (1 - into) * 2) else 0
		local level = math.clamp(p.glow + (1 - p.glow) * glint, 0, 1)
		local snare = hit(ctx, "snare") or 0
		return { Dimmer = { rel = p.scale * level - 1 }, ["ColorAdd.White"] = { rel = 0.5 * snare * glint } }
	end,
}
