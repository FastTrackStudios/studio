-- beams snapping to new positions one at a time in a scattered order — drops and breakdowns
return {
	family = "movement",
	about = "beams snapping to new positions one at a time in a scattered order — drops and breakdowns",
	kind = "move",
	weight = "heavy",
	tags = { "beams", "chaos" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Pan", 18 }, { "Tilt", 8 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -12 }, { "Tilt", -10 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 6 }, { "Tilt", 14 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -20 }, { "Tilt", 2 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 14 }, { "Tilt", -12 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -4 }, { "Tilt", 10 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 22 }, { "Tilt", -4 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -16 }, { "Tilt", -14 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Role = "Movers" },
		timing = {
			direction = "Forward",
			measure = 8,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		},
		tricks = { { Shuffle = 2311 } }
	},
}
