-- Out Of The Black: per frame. White glints popping out of the colour, one
-- cell at a time in a fixed scattered order (the same every time), each cell
-- once every bar: eight-ish a beat across the tower matrix. Rides the look.
local function scatter(chan: number): number -- a fixed 0..1 per cell
	local h = (chan * 2654435761) % 4294967296
	return (h % 1000) / 1000
end

return {
	family = "colour",
	about = "white glints popping out of the colour cell by cell in a fixed scattered order, each cell once a bar — the tower matrix in the last hook",
	kind = "continuous",
	weight = "light",
	tags = { "glint", "sparkle", "glimmer", "white" },
	song = "Out Of The Black",
	params = { glint = { default = 0.12, min = 0.02, max = 0.5 } },
	frame = function(ctx, f, p)
		local t = (ctx.beats / 4 + scatter(f.chan)) % 1          -- 0 at this cell's glint
		local w = if t < p.glint then (1 - t / p.glint) ^ 2 else 0
		return {
			["ColorAdd.White"] = { rel = w },
			["ColorAdd.Green"] = { rel = w },
			["ColorAdd.Blue"] = { rel = w },
			Dimmer = { rel = w * 0.4 },
		}
	end,
}
