-- every beam's iris pinching in and out together once a bar — choruses, a hit without touching the dimmer
return {
	family = "beam",
	about = "every beam's iris pinching in and out together once a bar — choruses, a hit without touching the dimmer",
	kind = "continuous",
	weight = "medium",
	tags = { "beam", "iris", "beat" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Iris", 0.3 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Iris", -0.3 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Beams" },
		timing = {
			direction = "Forward",
			measure = 4,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
