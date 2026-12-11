-- the chase at twice the pace, a point of light crossing every half bar — last choruses and drops
return {
	family = "intensity",
	about = "the chase at twice the pace, a point of light crossing every half bar — last choruses and drops",
	kind = "fill",
	weight = "heavy",
	tags = { "chase", "eighths" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.75 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Forward",
			measure = 2,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		}
	},
}
