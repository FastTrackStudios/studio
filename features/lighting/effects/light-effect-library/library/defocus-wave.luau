-- a soft patch travelling through a line of sharp gobos over four bars — bridges and outros
return {
	family = "beam",
	about = "a soft patch travelling through a line of sharp gobos over four bars — bridges and outros",
	kind = "continuous",
	weight = "light",
	tags = { "beam", "focus", "texture" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Focus", 0.25 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Focus", -0.25 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Beams" },
		timing = {
			direction = "Forward",
			measure = 16,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		}
	},
}
