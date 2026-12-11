-- beams lifting from the centre outward and settling back over four bars — bridges and pre-choruses
return {
	family = "movement",
	about = "beams lifting from the centre outward and settling back over four bars — bridges and pre-choruses",
	kind = "move",
	weight = "light",
	tags = { "beams", "fan" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Tilt", 16 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", -16 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Movers" },
		timing = {
			direction = "Forward",
			measure = 16,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 180,
			speed = { Master = "Song" }
		},
		tricks = { { Wings = 2 } }
	},
}
