-- the look washing toward pastel and back to full colour over four bars — verses, felt not seen
return {
	family = "colour",
	about = "the look washing toward pastel and back to full colour over four bars — verses, felt not seen",
	kind = "continuous",
	weight = "light",
	tags = { "colour", "drift" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { { ColorAdd = { channel = "White" } }, 0.4 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { { ColorAdd = { channel = "White" } }, 0 } } } },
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
