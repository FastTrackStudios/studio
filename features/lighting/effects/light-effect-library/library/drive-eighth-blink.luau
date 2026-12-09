-- Drive To LA: per frame. The down chorus: the tower lamps blinking on the
-- eighth notes, a different scattered third of them each eighth ("different
-- ones blinking each"), off between. Rides the look's level (relative).
local function noise(a: number, b: number): number
	local h = (a * 374761393 + b * 668265263) % 2147483647
	h = (h * 1274126177) % 2147483647
	return (h % 10007) / 10007
end

return {
	family = "intensity",
	about = "the lamps blinking on the eighths, a different scattered third each eighth, dark between — a down chorus",
	kind = "continuous",
	weight = "medium",
	tags = { "eighths", "scatter" },
	song = "Drive To LA",
	params = { share = { default = 0.35, min = 0.05, max = 1 } },
	frame = function(ctx, f, p)
		local e = math.floor(ctx.beats * 2)
		local ph = (ctx.beats * 2) % 1
		local on = noise(f.chan + 3, e) < p.share and ph < 0.6
		return { Dimmer = { rel = if on then 0 else -1 } }
	end,
}
