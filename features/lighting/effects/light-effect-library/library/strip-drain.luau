-- the bars emptying from one end over a bar and staying dark — the end of a section
return {
	family = "one-shot",
	about = "the bars emptying from one end over a bar and staying dark — the end of a section",
	kind = "stop",
	weight = "light",
	tags = { "bars", "drain", "stop-fx" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -1 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Role = "Bars" },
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
