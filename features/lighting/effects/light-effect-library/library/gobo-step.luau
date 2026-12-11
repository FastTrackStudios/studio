-- odd and even beams trading between two gobos every two bars — bridges and intros that want texture
return {
	family = "beam",
	about = "odd and even beams trading between two gobos every two bars — bridges and intros that want texture",
	kind = "continuous",
	weight = "light",
	tags = { "beam", "gobo", "texture" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { { GoboWheel = { slot = 0 } }, 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { { GoboWheel = { slot = 0 } }, 0.25 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Role = "Beams" },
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
