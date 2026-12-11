-- the wash snapping up on every beat and fading out before the next — drops and last choruses, a kick drum in light
return {
	family = "intensity",
	about = "the wash snapping up on every beat and fading out before the next — drops and last choruses, a kick drum in light",
	kind = "continuous",
	weight = "heavy",
	tags = { "pulse", "beat", "drop", "kick" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 0.02
			},
			{
				apply = { { Delta = { { "Dimmer", -0.7 } } } },
				ease = "Linear",
				transition = 1,
				width = 0.98
			}
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Forward",
			measure = 1,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
