-- single lights glinting to the hot colour on a deep base in a scattered order — pre-choruses and outros
return {
	family = "colour",
	about = "single lights glinting to the hot colour on a deep base in a scattered order — pre-choruses and outros",
	kind = "continuous",
	weight = "light",
	tags = { "colour", "sparkle", "glimmer" },
	recipe = {
		steps = {
			{ apply = { { Color = "Hot" } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Color = "Deep" } }, ease = "Linear", transition = 0, width = 7 }
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Forward",
			measure = 4,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		},
		tricks = { { Shuffle = 3319 } }
	},
}
