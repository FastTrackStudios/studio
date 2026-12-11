--!strict
-- The surge, shared by `surge` and the songs' names for it. A step-table
-- recipe: from near black to the look over two bars, steepening at the
-- end. The lane it is placed on chooses the fixtures.
return function(o: any)
	return {
		family = "one-shot",
		about = "from near black to the look over two bars, steepening at the end — the fill into a chorus, a tag or the outro",
		kind = "build",
		weight = "medium",
		tags = { "riser", "surge" },
		song = o.song,
		alias = o.alias,
		recipe = {
			steps = {
				{ apply = { { Delta = { { "Dimmer", -0.9 } } } }, ease = "Linear", transition = 0, width = 1 },
				{ apply = { { Delta = { { "Dimmer", -0.85 } } } }, ease = "Linear", transition = 1, width = 2 },
				{ apply = { { Delta = { { "Dimmer", -0.7 } } } }, ease = "Linear", transition = 1, width = 2 },
				{ apply = { { Delta = { { "Dimmer", -0.45 } } } }, ease = "Linear", transition = 1, width = 2 },
				{ apply = { { Delta = { { "Dimmer", 0 } } } }, ease = "Linear", transition = 1, width = 2 },
			},
			target = { Role = "Wash" },
			timing = { direction = "Forward", measure = 8, once = true, phase_offset_deg = 0, phase_spread_deg = 0, speed = { Master = "Song" } },
		},
	}
end
