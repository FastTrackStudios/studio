-- a slow shutter strobe swelling in and fading out of the look every two bars — bridges that want tension without a flash
return {
	family = "beam",
	about = "a slow shutter strobe swelling in and fading out of the look every two bars — bridges that want tension without a flash",
	kind = "continuous",
	weight = "medium",
	tags = { "strobe", "tension" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Strobe", 0.4 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Strobe", 0 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Beams" },
		timing = {
			direction = "Forward",
			measure = 8,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
