-- a ramp of light sliding along the wash and snapping back every two bars — post-choruses, harder than wave
return {
	family = "intensity",
	about = "a ramp of light sliding along the wash and snapping back every two bars — post-choruses, harder than wave",
	kind = "continuous",
	weight = "medium",
	tags = { "wave" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", -0.6 } } } },
				ease = "Linear",
				transition = 0,
				width = 0.02
			},
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 0.98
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
