-- single beams bursting into strobe for a moment in a scattered order — drops, sparse enough to stay a surprise
return {
	family = "beam",
	about = "single beams bursting into strobe for a moment in a scattered order — drops, sparse enough to stay a surprise",
	kind = "fill",
	weight = "medium",
	tags = { "strobe", "beam", "sparkle" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Strobe", 0.9 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Strobe", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Strobe", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Strobe", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Strobe", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Strobe", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Role = "Beams" },
		timing = {
			direction = "Forward",
			measure = 2,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		},
		tricks = { { Shuffle = 6131 } }
	},
}
