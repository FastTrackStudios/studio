-- one point of light travelling across every layer of the rig every two bars — last choruses, the biggest chase there is
return {
	family = "intensity",
	about = "one point of light travelling across every layer of the rig every two bars — last choruses, the biggest chase there is",
	kind = "continuous",
	weight = "heavy",
	tags = { "chase", "all" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = {
			Union = { { Role = "Key" }, { Role = "Wash" }, { Role = "Back" }, { Role = "Bars" } }
		},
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
