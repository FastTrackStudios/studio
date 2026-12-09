-- the whole wash swelling and settling together once a bar — choruses, the rig breathing with the beat
return {
	family = "intensity",
	about = "the whole wash swelling and settling together once a bar — choruses, the rig breathing with the beat",
	kind = "continuous",
	weight = "medium",
	tags = { "pulse", "beat", "chorus" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.5 } } } },
				ease = "Sine",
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
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
