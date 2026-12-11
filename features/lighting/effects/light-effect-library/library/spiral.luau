-- beams spiralling out from the focus in widening rings, then snapping back — pre-choruses and builds
return {
	family = "movement",
	about = "beams spiralling out from the focus in widening rings, then snapping back — pre-choruses and builds",
	kind = "build",
	weight = "medium",
	tags = { "beams", "riser", "spiral" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", 1.375 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 2.5406687 }, { "Tilt", 1.052379 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 2.9168153 }, { "Tilt", -2.916816 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -2.1047587 }, { "Tilt", -5.081337 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -6.875 }, { "Tilt", 0.0000012020632 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -3.157138 }, { "Tilt", 7.622007 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 6.8059025 }, { "Tilt", 6.8059053 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 10.162673 }, { "Tilt", -4.20952 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -0.0000002951408 }, { "Tilt", -12.375 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -12.7033415 }, { "Tilt", -5.261894 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -10.69499 }, { "Tilt", 10.694987 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 6.3142843 }, { "Tilt", 15.244011 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 17.875 }, { "Tilt", 0.0000049717855 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 7.366664 }, { "Tilt", -17.784683 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -14.584092 }, { "Tilt", -14.584081 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -20.325346 }, { "Tilt", 8.419021 } } } },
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
