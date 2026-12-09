-- Hey!: per frame, on the tower matrix. The instrumental "brought up": a
-- diagonal wave from bottom left to top right, green through yellow to white
-- and back, a beat a cell, full level everywhere — greens and yellows in motion.
return {
	family = "colour",
	about = "a diagonal colour wave bottom-left to top-right across the towers, green to yellow to white, full level — from Hey!",
	kind = "continuous",
	weight = "medium",
	tags = { "colour", "wave", "diagonal" },
	song = "Hey!",
	params = { bars = { default = 1, min = 0.25, max = 8 } },
	frame = function(ctx, f, p)
		local h = f.height
		local x = (f.side + 1) / 2
		local ph = (ctx.beats / (4 * p.bars) - (x + h) * 0.5) % 1
		local s = 0.5 - 0.5 * math.cos(ph * 2 * math.pi)  -- 0 green .. 1 bright
		return {
			["ColorAdd.Red"] = { rel = s },
			["ColorAdd.White"] = { rel = math.max(0, s - 0.7) * 2 },
			Dimmer = { rel = 0 },
		}
	end,
}
