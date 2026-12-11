-- a wave of light washing to the end of the rig and back every two bars — bridges, never jumps
return {
	family = "intensity",
	about = "a wave of light washing to the end of the rig and back every two bars — bridges, never jumps",
	kind = "continuous",
	weight = "light",
	tags = { "wave", "bridge" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.7 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Bounce",
			measure = 8,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		}
	},
}
