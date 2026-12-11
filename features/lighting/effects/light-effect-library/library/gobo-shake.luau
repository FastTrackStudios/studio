-- the gobo wheel jittering at the edge of its slot so the pattern shivers — drops and breakdowns
return {
	family = "beam",
	about = "the gobo wheel jittering at the edge of its slot so the pattern shivers — drops and breakdowns",
	kind = "continuous",
	weight = "medium",
	tags = { "beam", "gobo", "texture" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { { GoboWheel = { slot = 0 } }, 0.02 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { { GoboWheel = { slot = 0 } }, -0.02 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { { GoboWheel = { slot = 0 } }, 0.015 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { { GoboWheel = { slot = 0 } }, -0.01 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Role = "Beams" },
		timing = {
			direction = "Forward",
			measure = 1,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
