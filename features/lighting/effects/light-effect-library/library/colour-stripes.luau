-- the wash striped in pairs of each palette colour, the stripes swapping every two bars — choruses
return {
	family = "colour",
	about = "the wash striped in pairs of each palette colour, the stripes swapping every two bars — choruses",
	kind = "continuous",
	weight = "medium",
	tags = { "colour", "stripes", "chorus" },
	recipe = {
		steps = {
			{
				apply = { { Colors = { colors = { "Deep", "Hot" }, distribute = "cycle" } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Colors = { colors = { "Hot", "Deep" }, distribute = "cycle" } } },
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
		},
		tricks = { { Block = 2 } }
	},
}
