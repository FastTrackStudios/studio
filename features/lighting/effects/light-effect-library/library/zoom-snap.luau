-- beams snapping wide and closing slowly, odds against evens, once a bar — drops and heavy choruses
return {
	family = "beam",
	about = "beams snapping wide and closing slowly, odds against evens, once a bar — drops and heavy choruses",
	kind = "continuous",
	weight = "heavy",
	tags = { "beam", "zoom", "drop" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Zoom", 0.3 } } } },
				ease = "Linear",
				transition = 0,
				width = 0.02
			},
			{
				apply = { { Delta = { { "Zoom", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 0.98
			}
		},
		target = { Role = "Beams" },
		timing = {
			direction = "Forward",
			measure = 4,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 180,
			speed = { Master = "Song" }
		},
		tricks = { { Group = 2 } }
	},
}
