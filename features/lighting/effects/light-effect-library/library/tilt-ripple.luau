-- one nod running along the line of beams and gone — fills and pickups
return {
	family = "one-shot",
	about = "one nod running along the line of beams and gone — fills and pickups",
	kind = "fill",
	weight = "light",
	tags = { "beams", "ripple", "pickup", "mover-pop" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Tilt", 14 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", 0 } } } },
				ease = "Sine",
				transition = 1,
				width = 3
			}
		},
		target = { Role = "Movers" },
		timing = {
			direction = "Forward",
			measure = 8,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		}
	},
}
