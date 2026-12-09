-- beams rising and falling in sequence so a wave rolls along the truss every two bars — pre-choruses and bridges
return {
	family = "movement",
	about = "beams rising and falling in sequence so a wave rolls along the truss every two bars — pre-choruses and bridges",
	kind = "move",
	weight = "medium",
	tags = { "beams", "wave" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", 6.8883023 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", 12.7279215 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", 16.629831 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", 18 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", 16.629831 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", 12.7279215 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", 6.888299 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", -0.00000157361 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", -6.888302 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", -12.727924 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", -16.629835 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", -18 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", -16.62983 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", -12.727918 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", -6.888302 } } } },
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
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		}
	},
}
