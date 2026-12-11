-- beams rising and opening wide together, then settling back, over four bars — choruses and outros
return {
	family = "movement",
	about = "beams rising and opening wide together, then settling back, over four bars — choruses and outros",
	kind = "move",
	weight = "medium",
	tags = { "beams", "fan" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Tilt", 0 }, { "Zoom", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", 11 }, { "Zoom", 0.15 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", 19.052559 }, { "Zoom", 0.25980765 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", 22 }, { "Zoom", 0.3 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", 19.052559 }, { "Zoom", 0.25980762 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", 10.999996 }, { "Zoom", 0.14999995 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", -0.0000019233012 }, { "Zoom", -0.000000026226834 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", -11.000004 }, { "Zoom", -0.15000007 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", -19.052559 }, { "Zoom", -0.25980765 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", -22 }, { "Zoom", -0.3 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", -19.052555 }, { "Zoom", -0.2598076 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", -10.999994 }, { "Zoom", -0.14999993 } } } },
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
