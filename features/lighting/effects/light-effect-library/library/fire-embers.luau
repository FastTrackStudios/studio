-- Fire: per frame, drum-reactive. Embers along the bars: every cell glowing at
-- its own slow rate between a third and two thirds of its look, the kick
-- blowing on them (up to full). Until the show feeds it hits (`ctx.hits`), the
-- kick is the grid: 1 and 3.
local heard = { drums = false }
local function seed(x: number): number return (math.sin(x * 78.233) * 43758.5453) % 1 end
local function hit(ctx, piece: string): number?
	local h = ctx.hits and ctx.hits[piece]
	if type(h) == "table" then return h.level or 0 end
	if type(h) == "number" then return h end
	return nil
end

return {
	family = "intensity",
	about = "embers along the bars, each cell glowing at its own slow rate, the kick blowing on them (the grid's 1 and 3 until the show feeds it hits) — from Fire",
	kind = "continuous",
	weight = "light",
	tags = { "ember", "glow", "bars", "kick" },
	song = "Fire",
	params = { glow = { default = 0.45, min = 0, max = 1 }, scale = { default = 1, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local k = hit(ctx, "kick")
		if k and k > 0 then heard.drums = true end
		local kick
		if heard.drums then
			kick = k or 0
		else
			local b = (ctx.bar_phase * 4) % 2                         -- beats 1 and 3
			kick = math.clamp(1 - b * 2.5, 0, 1) ^ 2
		end
		local s = seed(f.chan)
		local glow = p.glow + 0.18 * math.sin(2 * math.pi * (ctx.secs * (0.3 + 0.5 * s) + s))
		local level = math.clamp(math.max(glow, kick), 0, 1)
		return { Dimmer = { rel = p.scale * level - 1 } }  -- over a look at full
	end,
}
