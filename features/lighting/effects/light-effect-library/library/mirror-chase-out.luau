-- two points of light leaving the centre for both edges once a bar — choruses, symmetric rigs
return {
	family = "intensity",
	about = "two points of light leaving the centre for both edges once a bar — choruses, symmetric rigs",
	kind = "continuous",
	weight = "medium",
	tags = { "chase", "symmetric", "centre-out" },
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
			direction = "Forward",
			measure = 4,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		},
		tricks = { { Wings = 2 } }
	},
}
