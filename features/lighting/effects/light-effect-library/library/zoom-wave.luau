-- beams opening and closing in sequence so a wave of width rolls along the rig every two bars — pre-choruses
return {
	family = "beam",
	about = "beams opening and closing in sequence so a wave of width rolls along the rig every two bars — pre-choruses",
	kind = "continuous",
	weight = "medium",
	tags = { "beam", "zoom", "wave" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Zoom", 0.25 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Zoom", -0.25 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Beams" },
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
