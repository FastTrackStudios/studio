-- a strobing beam travelling along the rig once a bar, the rest steady — last choruses
return {
	family = "beam",
	about = "a strobing beam travelling along the rig once a bar, the rest steady — last choruses",
	kind = "fill",
	weight = "heavy",
	tags = { "strobe", "chase" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Strobe", 0.8 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Strobe", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Strobe", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Strobe", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Role = "Beams" },
		timing = {
			direction = "Forward",
			measure = 4,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		}
	},
}
