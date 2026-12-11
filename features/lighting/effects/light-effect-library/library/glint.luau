-- white glints popping out of the look lamp by lamp in a fixed scattered order, each lamp once a bar — a lift on a chorus without moving the look
local function scatter(chan: number): number
	local v = math.sin(chan * 12.9898) * 43758.5453
	return v - math.floor(v)
end

return {
	family = "colour",
	about = "white glints popping out of the look lamp by lamp in a fixed scattered order, each lamp once a bar — a lift on a chorus without moving the look",
	kind = "continuous",
	weight = "light",
	tags = { "glint", "sparkle", "white" },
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
