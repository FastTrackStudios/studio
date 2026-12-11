-- two soft bumps of light gliding along the bars every two bars — verses and outros
return {
	family = "strip",
	about = "two soft bumps of light gliding along the bars every two bars — verses and outros",
	kind = "continuous",
	weight = "light",
	tags = { "bars", "wave" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.9 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Bars" },
		timing = {
			direction = "Forward",
			measure = 8,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 720,
			speed = { Master = "Song" }
		}
	},
}
