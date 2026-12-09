-- a tiny fast flicker across the wash like light on water — intros and ambient verses, barely there
return {
	family = "intensity",
	about = "a tiny fast flicker across the wash like light on water — intros and ambient verses, barely there",
	kind = "continuous",
	weight = "light",
	tags = { "flicker", "glimmer", "ambient" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0.08 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.08 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Forward",
			measure = 0.5,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		},
		tricks = { { Shuffle = 3301 } }
	},
}
