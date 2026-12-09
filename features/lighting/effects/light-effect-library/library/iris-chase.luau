-- a pinched iris travelling along the rig, each beam snapping open as the next closes, once a bar — choruses
return {
	family = "beam",
	about = "a pinched iris travelling along the rig, each beam snapping open as the next closes, once a bar — choruses",
	kind = "continuous",
	weight = "medium",
	tags = { "beam", "iris", "chase" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Iris", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 0.02
			},
			{
				apply = { { Delta = { { "Iris", -0.5 } } } },
				ease = "Linear",
				transition = 1,
				width = 0.98
			}
		},
		target = { Role = "Beams" },
		timing = {
			direction = "Forward",
			measure = 4,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		}
	},
}
