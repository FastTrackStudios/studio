-- the two halves of the rig circling opposite ways so the beams meet and part over four bars — choruses and outros
return {
	family = "movement",
	about = "the two halves of the rig circling opposite ways so the beams meet and part over four bars — choruses and outros",
	kind = "move",
	weight = "medium",
	tags = { "beams", "circle", "chorus" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", 18 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 6.8883023 }, { "Tilt", 16.629831 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 12.7279215 }, { "Tilt", 12.7279215 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 16.629831 }, { "Tilt", 6.888299 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 18 }, { "Tilt", -0.00000157361 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 16.629831 }, { "Tilt", -6.888302 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 12.7279215 }, { "Tilt", -12.727924 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 6.888299 }, { "Tilt", -16.629835 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -0.00000157361 }, { "Tilt", -18 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -6.888302 }, { "Tilt", -16.62983 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -12.727924 }, { "Tilt", -12.727918 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -16.629835 }, { "Tilt", -6.888302 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -18 }, { "Tilt", 0.00000314722 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -16.62983 }, { "Tilt", 6.8883076 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -12.727918 }, { "Tilt", 12.7279215 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -6.888302 }, { "Tilt", 16.629833 } } } },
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
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		},
		tricks = { { Invert = "Pan" } }
	},
}
