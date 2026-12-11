-- every beam opening and closing together once a bar — choruses, the beams breathing with the beat
return {
	family = "beam",
	about = "every beam opening and closing together once a bar — choruses, the beams breathing with the beat",
	kind = "continuous",
	weight = "medium",
	tags = { "beam", "zoom", "beat" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Zoom", 0.25 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Zoom", -0.25 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Movers" },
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
