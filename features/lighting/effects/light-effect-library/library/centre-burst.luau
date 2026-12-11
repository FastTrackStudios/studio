-- a burst of light leaving the centre of the bars for both ends and gone — hits and downbeats
return {
	family = "one-shot",
	about = "a burst of light leaving the centre of the bars for both ends and gone — hits and downbeats",
	kind = "hit",
	weight = "medium",
	tags = { "burst", "bars", "centre-out" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0.6 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0.35 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0.15 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 5
			}
		},
		target = { Role = "Bars" },
		timing = {
			direction = "Forward",
			measure = 2,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		},
		tricks = { { Wings = 2 } }
	},
}
