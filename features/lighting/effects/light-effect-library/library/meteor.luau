-- comets falling through the bars from scattered places every half bar — drops and last choruses
return {
	family = "strip",
	about = "comets falling through the bars from scattered places every half bar — drops and last choruses",
	kind = "fill",
	weight = "medium",
	tags = { "bars", "comet", "meteor" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.3 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.55 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.75 } } } },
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
				apply = { { Delta = { { "Dimmer", -1 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -1 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -1 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Role = "Bars" },
		timing = {
			direction = "Forward",
			measure = 2,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		},
		tricks = { { Shuffle = 1109 } }
	},
}
