-- the wash going out light by light over a bar and staying dark — the end of a section, a breakdown arriving
return {
	family = "one-shot",
	about = "the wash going out light by light over a bar and staying dark — the end of a section, a breakdown arriving",
	kind = "stop",
	weight = "light",
	tags = { "drain", "stop-fx" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Build",
			measure = 4,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		},
		tricks = { "Reverse" }
	},
}
