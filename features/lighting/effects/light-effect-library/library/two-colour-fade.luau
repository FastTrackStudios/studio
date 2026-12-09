-- the whole wash crossfading between the palette's two colours every two bars — verses and bridges
return {
	family = "colour",
	about = "the whole wash crossfading between the palette's two colours every two bars — verses and bridges",
	kind = "continuous",
	weight = "light",
	tags = { "colour", "fade" },
	recipe = {
		steps = {
			{ apply = { { Color = "Deep" } }, ease = "Linear", transition = 1, width = 1 },
			{ apply = { { Color = "Hot" } }, ease = "Linear", transition = 1, width = 1 }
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
