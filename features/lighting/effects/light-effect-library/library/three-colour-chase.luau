-- three palette colours laid along the wash and walking across it every two bars — choruses
return {
	family = "colour",
	about = "three palette colours laid along the wash and walking across it every two bars — choruses",
	kind = "continuous",
	weight = "medium",
	tags = { "colour", "chase" },
	recipe = {
		steps = {
			{ apply = { { Color = "Deep" } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Color = "Hot" } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Color = "Cool" } }, ease = "Linear", transition = 0, width = 1 }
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
