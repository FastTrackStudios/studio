-- beams lit as they rise and dark as they fall, so light only ever climbs — builds and pre-choruses
return {
	family = "movement",
	about = "beams lit as they rise and dark as they fall, so light only ever climbs — builds and pre-choruses",
	kind = "build",
	weight = "medium",
	tags = { "beams", "riser" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Tilt", 0 }, { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", 6.8883023 }, { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", 12.7279215 }, { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", 16.629831 }, { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", 18 }, { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", 16.629831 }, { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", 12.7279215 }, { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", 6.888299 }, { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", -0.00000157361 }, { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", -6.888302 }, { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", -12.727924 }, { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", -16.629835 }, { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", -18 }, { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", -16.62983 }, { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", -12.727918 }, { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", -6.888302 }, { "Dimmer", 0 } } } },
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
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
