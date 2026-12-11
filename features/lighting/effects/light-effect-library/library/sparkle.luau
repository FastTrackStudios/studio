-- single lights twinkling across the wash in a scattered order — pre-choruses, outros and ballad choruses
return {
	family = "intensity",
	about = "single lights twinkling across the wash in a scattered order — pre-choruses, outros and ballad choruses",
	kind = "continuous",
	weight = "light",
	tags = { "sparkle", "glimmer" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.85 } } } },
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
		tricks = { { Shuffle = 1741 } }
	},
}
