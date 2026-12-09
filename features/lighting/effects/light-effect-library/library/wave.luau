-- a soft wave of light passing along the wash every two bars — pre-choruses and outros
return {
	family = "intensity",
	about = "a soft wave of light passing along the wash every two bars — pre-choruses and outros",
	kind = "continuous",
	weight = "light",
	tags = { "wave" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.6 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Forward",
			measure = 8,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		}
	},
}
