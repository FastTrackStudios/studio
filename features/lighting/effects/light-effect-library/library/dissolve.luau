-- the bars' pixels dropping out one by one in a scattered order over two bars and staying dark — outros
return {
	family = "one-shot",
	about = "the bars' pixels dropping out one by one in a scattered order over two bars and staying dark — outros",
	kind = "ending",
	weight = "light",
	tags = { "fade", "bars", "outro" },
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
			measure = 8,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		},
		tricks = { { Shuffle = 1327 } }
	},
}
