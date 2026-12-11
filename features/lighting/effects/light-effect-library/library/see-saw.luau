-- odds rising as evens fall in a smooth see-saw once a bar — verses and bridges, gentler than alternate
return {
	family = "intensity",
	about = "odds rising as evens fall in a smooth see-saw once a bar — verses and bridges, gentler than alternate",
	kind = "continuous",
	weight = "light",
	tags = { "odd-even", "verse" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.6 } } } },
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
			phase_spread_deg = 180,
			speed = { Master = "Song" }
		},
		tricks = { { Group = 2 } }
	},
}
