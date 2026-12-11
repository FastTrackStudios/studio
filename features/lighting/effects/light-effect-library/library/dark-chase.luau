-- a dark hole travelling across a lit wash once a bar — choruses on a full stage, motion without more light
return {
	family = "intensity",
	about = "a dark hole travelling across a lit wash once a bar — choruses on a full stage, motion without more light",
	kind = "continuous",
	weight = "medium",
	tags = { "chase", "negative" },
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
			direction = "Negative",
			measure = 4,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		}
	},
}
