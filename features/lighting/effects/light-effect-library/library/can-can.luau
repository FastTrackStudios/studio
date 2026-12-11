-- beams kicking left and right on the beat while they rise and fall, odds against evens — last choruses
return {
	family = "movement",
	about = "beams kicking left and right on the beat while they rise and fall, odds against evens — last choruses",
	kind = "move",
	weight = "heavy",
	tags = { "beams", "beat", "chorus" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Pan", 14 }, { "Tilt", 0 } } } },
				ease = "Sine",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -14 }, { "Tilt", 8.485281 } } } },
				ease = "Sine",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 14 }, { "Tilt", 12 } } } },
				ease = "Sine",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -14 }, { "Tilt", 8.485281 } } } },
				ease = "Sine",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 14 }, { "Tilt", -0.0000010490733 } } } },
				ease = "Sine",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -14 }, { "Tilt", -8.485283 } } } },
				ease = "Sine",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 14 }, { "Tilt", -12 } } } },
				ease = "Sine",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -14 }, { "Tilt", -8.485278 } } } },
				ease = "Sine",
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
			phase_spread_deg = 180,
			speed = { Master = "Song" }
		},
		tricks = { { Group = 2 } }
	},
}
