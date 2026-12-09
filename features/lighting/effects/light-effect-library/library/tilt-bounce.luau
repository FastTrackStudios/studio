-- beams dropping hard and bouncing back like a ball every half bar — drops and breakdowns
return {
	family = "movement",
	about = "beams dropping hard and bouncing back like a ball every half bar — drops and breakdowns",
	kind = "move",
	weight = "heavy",
	tags = { "beams", "bounce", "drop" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Tilt", -12 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", 4 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", -6 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", 0 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Movers" },
		timing = {
			direction = "Forward",
			measure = 2,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
