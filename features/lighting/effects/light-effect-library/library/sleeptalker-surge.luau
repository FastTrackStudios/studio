-- Sleeptalker (JT's Senior Recital): from near black to the look over two bars, steepening at the end - the tag's surge into the last chorus
-- A step-table recipe: plays on any Studio with the effect library. The
-- lane it is placed on chooses the fixtures.
return {
	family = "one-shot",
	about = "from near black to the look over two bars, steepening at the end — a short surge into a chorus",
	kind = "build",
	weight = "medium",
	tags = { "riser", "surge" },
	song = "Sleeptalker",
	recipe = {
		steps = {
			{ apply = { { Delta = { { "Dimmer", -0.9 } } } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Delta = { { "Dimmer", -0.85 } } } }, ease = "Linear", transition = 1, width = 2 },
			{ apply = { { Delta = { { "Dimmer", -0.7 } } } }, ease = "Linear", transition = 1, width = 2 },
			{ apply = { { Delta = { { "Dimmer", -0.45 } } } }, ease = "Linear", transition = 1, width = 2 },
			{ apply = { { Delta = { { "Dimmer", 0 } } } }, ease = "Linear", transition = 1, width = 2 }
		},
		target = { Role = "Wash" },
		timing = { direction = "Forward", measure = 8, once = true, phase_offset_deg = 0, phase_spread_deg = 0, speed = { Master = "Song" } },
	},
}
