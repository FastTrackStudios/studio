-- every fourth pixel lit and running along the bars once a bar — choruses, the pixel chase
return {
	family = "strip",
	about = "every fourth pixel lit and running along the bars once a bar — choruses, the pixel chase",
	kind = "continuous",
	weight = "medium",
	tags = { "bars", "chase" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Role = "Bars" },
		timing = {
			direction = "Forward",
			measure = 4,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		}
	},
}
