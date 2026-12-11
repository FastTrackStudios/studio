-- circles spread round the rig so the beams turn like spokes of a wheel — choruses and outros
return {
	family = "movement",
	about = "circles spread round the rig so the beams turn like spokes of a wheel — choruses and outros",
	kind = "move",
	weight = "medium",
	tags = { "beams", "circle", "chorus" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", 16 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 6.1229353 }, { "Tilt", 14.782072 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 11.313708 }, { "Tilt", 11.313708 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 14.782072 }, { "Tilt", 6.1229324 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 16 }, { "Tilt", -0.0000013987644 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 14.782072 }, { "Tilt", -6.122935 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 11.313708 }, { "Tilt", -11.31371 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 6.1229324 }, { "Tilt", -14.782075 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -0.0000013987644 }, { "Tilt", -16 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -6.122935 }, { "Tilt", -14.782071 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -11.31371 }, { "Tilt", -11.3137045 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -14.782075 }, { "Tilt", -6.122935 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -16 }, { "Tilt", 0.0000027975289 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -14.782071 }, { "Tilt", 6.12294 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -11.3137045 }, { "Tilt", 11.313708 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -6.122935 }, { "Tilt", 14.782074 } } } },
				ease = "Linear",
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
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		}
	},
}
