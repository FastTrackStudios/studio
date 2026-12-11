-- the hot colour sweeping along the bars with the deep colour behind it and dark behind that — a section change
return {
	family = "one-shot",
	about = "the hot colour sweeping along the bars with the deep colour behind it and dark behind that — a section change",
	kind = "transition",
	weight = "medium",
	tags = { "colour", "wipe", "section-change" },
	recipe = {
		steps = {
			{
				apply = { { Color = "Hot" }, { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Color = "Deep" }, { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Color = "Deep" }, { Delta = { { "Dimmer", -1 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Role = "Bars" },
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
