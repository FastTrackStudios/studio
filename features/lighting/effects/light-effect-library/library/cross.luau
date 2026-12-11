-- odd beams swinging one way as even beams swing the other, crossing every two bars — choruses
return {
	family = "movement",
	about = "odd beams swinging one way as even beams swing the other, crossing every two bars — choruses",
	kind = "move",
	weight = "medium",
	tags = { "beams", "cross", "chorus" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 9.94977 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 18.384775 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 24.020866 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 26 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 24.020866 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 18.384775 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 9.949765 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -0.000002272992 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -9.949769 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -18.384779 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -24.020872 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -26 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -24.020866 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -18.38477 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -9.949769 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Movers" },
		timing = {
			direction = "Forward",
			measure = 8,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 180,
			speed = { Master = "Song" }
		},
		tricks = { { Group = 2 } }
	},
}
