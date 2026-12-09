-- DTLA Cinematic Intro: per frame. Little glows: every lamp breathing on
-- its own slow cycle (four to seven bars), so the towers shimmer like
-- embers rather than pulse together — "almost like little glows as opposed
-- to anything you can really see". Rides the look's level (relative).
local function scatter(chan: number): number
	local h = (chan * 2654435761) % 4294967296
	return (h % 1000) / 1000
end

return {
	family = "intensity",
	about = "every lamp breathing on its own slow cycle, so the towers glow like embers rather than pulse together — the pads",
	kind = "continuous",
	weight = "light",
	tags = { "glow", "ember", "glimmer", "ambient" },
	song = "DTLA Cinematic Intro",
	params = { depth = { default = 0.8, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local s = scatter(f.chan)
		local period = 16 + 12 * s                      -- beats
		local g = 0.5 - 0.5 * math.cos(2 * math.pi * (ctx.beats / period + s))
		return { Dimmer = { rel = -p.depth * (1 - g) } }
	end,
}
