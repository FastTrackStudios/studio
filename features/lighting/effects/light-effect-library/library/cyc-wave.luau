-- one swell of light rolling across the back wall and bars and gone — cymbal swells and section changes
return {
	family = "one-shot",
	about = "one swell of light rolling across the back wall and bars and gone — cymbal swells and section changes",
	kind = "hit",
	weight = "light",
	tags = { "bloom", "swell", "back", "bars", "cymbal" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0.12940952 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0.25 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0.35355338 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0.43301272 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0.48296294 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0.5 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0.4829629 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0.4330127 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0.35355338 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0.24999991 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0.12940946 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			}
		},
		target = { Union = { { Role = "Back" }, { Role = "Bars" } } },
		timing = {
			direction = "Forward",
			measure = 4,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		}
	},
}
