-- Hey!: per frame. "Stuttery lights where everything goes on way brighter
-- than it will be for the rest of the verse" (the artist, top of Verse 1b): every
-- sixteenth each fixture is on or off by a fixed scatter, three in four on,
-- so the whole stage flickers bright. Rides the look: on adds `lift`.
local function scatter(chan: number, n: number): number
	local v = math.sin(chan * 12.9898 + n * 78.233) * 43758.5453
	return v - math.floor(v)
end

return {
	family = "intensity",
	about = "the whole stage stuttering bright in sixteenths, each fixture on or off by a fixed scatter, three in four on — from Hey!",
	kind = "fill",
	weight = "heavy",
	tags = { "stutter", "sixteenths" },
	song = "Hey!",
	params = { lift = { default = 0.6, min = 0, max = 1 }, on = { default = 0.75, min = 0.1, max = 1 } },
	frame = function(ctx, f, p)
		local n = math.floor(ctx.beats * 4)
		local on = scatter(f.chan, n) < p.on
		return {
			Dimmer = { rel = if on then p.lift else -1 },
			["ColorAdd.White"] = { rel = if on then 0.35 else 0 },
		}
	end,
}
