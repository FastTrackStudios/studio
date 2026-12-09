-- red, green and blue bands scrolling along the bars every two bars — party choruses and outros
return {
	family = "strip",
	about = "red, green and blue bands scrolling along the bars every two bars — party choruses and outros",
	kind = "continuous",
	weight = "medium",
	tags = { "colour", "rainbow", "bars", "party" },
	recipe = {
		steps = {
			{ apply = { { Color = "Red" } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Color = "Green" } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Color = "Blue" } }, ease = "Linear", transition = 0, width = 1 }
		},
		target = { Role = "Bars" },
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
