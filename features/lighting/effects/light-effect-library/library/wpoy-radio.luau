-- WORST PART OF YOU: per frame, drum-reactive. The intro (the artist: "I want the
-- lights to almost mimic those radio drums. And instead of just being static
-- on, I want it to almost flicker"): every fixture flickers like a bad radio
-- signal, a little apart from the rest, and the drums punch through it — each
-- kick and snare a clean bright hit with the flicker on its tail. Rides a look
-- at full (relative).
local function seed(x: number): number return (math.sin(x * 17.17) * 43758.5453) % 1 end
local function hit(ctx, piece: string): number?
	local h = ctx.hits and ctx.hits[piece]
	if type(h) == "table" then return h.level or 0 end
	if type(h) == "number" then return h end
	return nil
end

return {
	family = "intensity",
	about = "a bad-radio flicker on every fixture, each kick and snare punching through it clean — the intro's radio drums",
	kind = "continuous",
	weight = "medium",
	tags = { "radio", "flicker", "drums" },
	song = "WORST PART OF YOU",
	params = { base = { default = 0.3, min = 0, max = 1 }, scale = { default = 1, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local step = math.floor(ctx.secs * 24)                       -- 24 flicker steps a second
		local s = seed(step * 1.7 + f.chan * 0.37)
		local flick = if s < 0.35 then 0.05 else (p.base + (1 - p.base) * 0.4 * s)
		local drums = math.max(hit(ctx, "kick") or 0, hit(ctx, "snare") or 0)
		local level = math.max(flick, drums)
		return { Dimmer = { rel = p.scale * level - 1 } }
	end,
}
