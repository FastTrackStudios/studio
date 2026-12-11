-- the pulse on tap tempo — busking a set with no track running
return {
	family = "intensity",
	about = "the pulse on tap tempo — busking a set with no track running",
	kind = "continuous",
	weight = "medium",
	tags = { "pulse", "tap" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.5 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Forward",
			measure = 4,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Tap" }
		}
	},
}
