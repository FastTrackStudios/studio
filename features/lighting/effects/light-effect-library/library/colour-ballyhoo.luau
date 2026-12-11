-- every light snapping through the palette in a scattered order every two bars — party choruses
return {
	family = "colour",
	about = "every light snapping through the palette in a scattered order every two bars — party choruses",
	kind = "continuous",
	weight = "heavy",
	tags = { "colour", "chaos", "party" },
	recipe = {
		steps = {
			{ apply = { { Color = "Deep" } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Color = "Hot" } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Color = "Cool" } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Color = "Warm" } }, ease = "Linear", transition = 0, width = 1 }
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Forward",
			measure = 8,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		},
		tricks = { { Shuffle = 2203 } }
	},
}
