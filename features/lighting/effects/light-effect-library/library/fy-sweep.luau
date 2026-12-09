-- For You: per frame, on the tower matrix (or any row of fixtures). "Something
-- that accents each of those big chord change sweeps … every 2 measures"
-- (the artist, the second chorus): on each two-bar downbeat a bright gold front
-- sweeps across the stage, left to right, then right to left on the next,
-- and settles back into the look behind it.
return {
	family = "intensity",
	about = "on every two-bar downbeat a bright front sweeps across the stage, alternating direction, settling behind it — the chord changes",
	kind = "continuous",
	weight = "medium",
	tags = { "sweep", "downbeat" },
	song = "For You",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { bars = { default = 2, min = 1, max = 8 }, depth = { default = 0.45, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local len = 4 * p.bars
		local n = math.floor(ctx.beats / len)
		local t = (ctx.beats % len)                         -- beats since the chord change
		local x = (f.x + 3.6) / 7.2
		if n % 2 == 1 then x = 1 - x end
		local front = t / 1.5                               -- across the stage in a beat and a half
		local d = front - x
		local lit = if d >= 0 then math.exp(-d * 2.5) else 0
		return {
			Dimmer = { rel = -p.depth * (1 - lit) },
			["ColorAdd.White"] = { rel = lit * 0.5 },
			["ColorAdd.Red"] = { rel = lit * 0.4 },
		}
	end,
}
