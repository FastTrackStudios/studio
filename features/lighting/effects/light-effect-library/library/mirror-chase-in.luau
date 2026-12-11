-- two points of light closing from both edges to the centre once a bar — pre-choruses, symmetric rigs
return {
	family = "intensity",
	about = "two points of light closing from both edges to the centre once a bar — pre-choruses, symmetric rigs",
	kind = "continuous",
	weight = "medium",
	tags = { "chase", "symmetric", "centre-in" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.8 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Reverse",
			measure = 4,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		},
		tricks = { { Wings = 2 } }
	},
}
