-- two quick lifts and a rest every two bars — intros, breakdowns and anything tense
return {
	family = "intensity",
	about = "two quick lifts and a rest every two bars — intros, breakdowns and anything tense",
	kind = "continuous",
	weight = "medium",
	tags = { "pulse", "tension" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0.35 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0.35 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 5
			}
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Forward",
			measure = 8,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
