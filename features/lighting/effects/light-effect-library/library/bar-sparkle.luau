-- single pixels lifting in a scattered order across the bars — pre-choruses and ballad choruses
return {
	family = "strip",
	about = "single pixels lifting in a scattered order across the bars — pre-choruses and ballad choruses",
	kind = "continuous",
	weight = "light",
	tags = { "sparkle", "bars", "glimmer" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0.25 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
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
		tricks = { { Shuffle = 907 } }
	},
}
