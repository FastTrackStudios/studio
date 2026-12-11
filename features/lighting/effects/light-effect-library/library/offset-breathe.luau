-- a slow swell rolling across the wash over two bars — verses, the stage breathing in sequence
return {
	family = "intensity",
	about = "a slow swell rolling across the wash over two bars — verses, the stage breathing in sequence",
	kind = "continuous",
	weight = "light",
	tags = { "breathe", "wave", "verse" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.4 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Forward",
			measure = 8,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		}
	},
}
