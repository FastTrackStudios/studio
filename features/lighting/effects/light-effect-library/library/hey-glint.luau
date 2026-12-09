-- Hey!: per frame, on the tower matrix. White glints popping out of the
-- green, one cell at a time in a fixed scattered order, each cell once a bar
-- (Out Of The Black's sparkle, made to whiten a green look: it adds red and
-- blue as well as white). The second pass of the double chorus, and Verse 3
-- from the artist's measure 65.
local function scatter(chan: number): number
	local v = math.sin(chan * 12.9898) * 43758.5453
	return v - math.floor(v)
end

return {
	family = "colour",
	about = "white glints popping out of a green look cell by cell in a fixed scattered order, each cell once a bar — from Hey!",
	kind = "continuous",
	weight = "light",
	tags = { "glint", "sparkle", "glimmer", "white" },
	song = "Hey!",
	params = { glint = { default = 0.1, min = 0.02, max = 0.5 } },
	frame = function(ctx, f, p)
		local t = (ctx.beats / 4 + scatter(f.chan)) % 1
		local w = if t < p.glint then (1 - t / p.glint) ^ 2 else 0
		return {
			["ColorAdd.White"] = { rel = w },
			["ColorAdd.Red"] = { rel = w * 1.6 },
			["ColorAdd.Blue"] = { rel = w * 1.6 },
			Dimmer = { rel = w * 0.5 },
		}
	end,
}
