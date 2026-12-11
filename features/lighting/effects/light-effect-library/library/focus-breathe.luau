-- gobos drifting in and out of sharpness together over four bars — intros and bridges, texture rather than motion
return {
	family = "beam",
	about = "gobos drifting in and out of sharpness together over four bars — intros and bridges, texture rather than motion",
	kind = "continuous",
	weight = "light",
	tags = { "beam", "focus", "texture" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Focus", 0.2 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Focus", -0.2 } } } },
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
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
