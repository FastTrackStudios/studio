-- the wash filling from the centre to both edges over two bars — a chorus arriving, symmetric rigs
return {
	family = "intensity",
	about = "the wash filling from the centre to both edges over two bars — a chorus arriving, symmetric rigs",
	kind = "transition",
	weight = "medium",
	tags = { "fill-up", "centre-out", "section-change" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", -0.7 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Build",
			measure = 8,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		},
		tricks = { { Wings = 2 }, "Reverse" }
	},
}
