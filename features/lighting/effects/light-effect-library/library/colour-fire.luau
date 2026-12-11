-- an amber look guttering between red and orange, different everywhere — under a warm look in intros and bridges
return {
	family = "colour",
	about = "an amber look guttering between red and orange, different everywhere — under a warm look in intros and bridges",
	kind = "continuous",
	weight = "light",
	tags = { "colour", "fire", "warm" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { { ColorAdd = { channel = "Green" } }, 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { { ColorAdd = { channel = "Green" } }, -0.25 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { { ColorAdd = { channel = "Green" } }, -0.1 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { { ColorAdd = { channel = "Green" } }, -0.35 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { { ColorAdd = { channel = "Green" } }, -0.05 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { { ColorAdd = { channel = "Green" } }, -0.3 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { { ColorAdd = { channel = "Green" } }, -0.15 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { { ColorAdd = { channel = "Green" } }, -0.2 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Forward",
			measure = 4,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		},
		tricks = { { Shuffle = 5501 } }
	},
}
