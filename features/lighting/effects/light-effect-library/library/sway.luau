-- every beam swinging slowly side to side together over four bars — verses and ballads
return {
	family = "movement",
	about = "every beam swinging slowly side to side together over four bars — verses and ballads",
	kind = "move",
	weight = "light",
	tags = { "beams", "sway", "ballad" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 9.567086 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 17.67767 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 23.096987 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 25 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 23.096987 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 17.67767 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 9.567081 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -0.0000021855694 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -9.567085 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -17.677671 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -23.096992 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -25 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -23.096987 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -17.677664 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -9.567085 }, { "Tilt", 0 } } } },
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
		}
	},
}
