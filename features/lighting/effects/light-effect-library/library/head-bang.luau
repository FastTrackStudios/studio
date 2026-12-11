-- beams snapping up and falling back, odds against evens, once a bar — heavy choruses and drops
return {
	family = "movement",
	about = "beams snapping up and falling back, odds against evens, once a bar — heavy choruses and drops",
	kind = "move",
	weight = "heavy",
	tags = { "beams", "beat", "drop" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Tilt", 12 } } } },
				ease = "Linear",
				transition = 0,
				width = 0.02
			},
			{
				apply = { { Delta = { { "Tilt", -12 } } } },
				ease = "Linear",
				transition = 1,
				width = 0.98
			}
		},
		target = { Role = "Movers" },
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
