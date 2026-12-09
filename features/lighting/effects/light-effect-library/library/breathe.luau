-- the whole wash swelling slowly over four bars — verses and bridges, movement without being busy
return {
	family = "intensity",
	about = "the whole wash swelling slowly over four bars — verses and bridges, movement without being busy",
	kind = "continuous",
	weight = "light",
	tags = { "breathe", "ambient", "verse" },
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
			measure = 16,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
