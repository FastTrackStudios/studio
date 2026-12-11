-- one half of the stage in each palette colour, the halves swapping every two bars — post-choruses and bridges
return {
	family = "colour",
	about = "one half of the stage in each palette colour, the halves swapping every two bars — post-choruses and bridges",
	kind = "continuous",
	weight = "medium",
	tags = { "colour", "split", "sides" },
	recipe = {
		steps = {
			{
				apply = { { Colors = { colors = { "Deep", "Hot" }, distribute = "block" } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Colors = { colors = { "Hot", "Deep" }, distribute = "block" } } },
				ease = "Linear",
				transition = 0,
				width = 1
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
