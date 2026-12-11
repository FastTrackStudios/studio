-- the chase in pairs, a wider point of light crossing the wash once a bar — choruses on a big wash
return {
	family = "intensity",
	about = "the chase in pairs, a wider point of light crossing the wash once a bar — choruses on a big wash",
	kind = "continuous",
	weight = "medium",
	tags = { "chase", "chorus" },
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
		tricks = { { Block = 2 } }
	},
}
