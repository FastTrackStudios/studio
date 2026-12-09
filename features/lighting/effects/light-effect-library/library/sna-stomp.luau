-- Seven Nation Army: per frame. The chorus "goes dummy": every quarter
-- flashes white on one half of the stage and leaves it red: stage right on
-- 1 and 3, stage left on 2 and 4, a hard flash falling in a third of a
-- beat. Under it the look's red stays up. Rides the look (relative).
return {
	family = "intensity",
	about = "a white flash on every quarter, stage right on 1 and 3, stage left on 2 and 4, over red — the chorus going all out, in time",
	kind = "continuous",
	weight = "heavy",
	tags = { "stomp", "sides", "white", "quarters" },
	song = "Seven Nation Army",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { base = { default = 0.55, min = 0, max = 1 }, flash = { default = 0.33, min = 0.1, max = 1 } },
	frame = function(ctx, f, p)
		local beat = math.floor(ctx.beats + 0.001)
		local right = f.x < -0.6
		local mine = (beat % 2 == 0) == right
		local v = if mine then math.clamp(1 - ctx.beat_phase / p.flash, 0, 1) else 0
		local level = p.base + (1 - p.base) * v
		return {
			Dimmer = { rel = level - 1 },
			["ColorAdd.White"] = { rel = v },
			["ColorAdd.Green"] = { rel = v * 0.9 },
			["ColorAdd.Blue"] = { rel = v * 0.9 },
		}
	end,
}
