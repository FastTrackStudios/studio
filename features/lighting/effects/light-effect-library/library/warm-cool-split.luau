-- warm and cool white trading on odds and evens every four bars — verses that want colour without colour
return {
	family = "colour",
	about = "warm and cool white trading on odds and evens every four bars — verses that want colour without colour",
	kind = "continuous",
	weight = "light",
	tags = { "colour", "white", "odd-even" },
	recipe = {
		steps = {
			{ apply = { { Color = "Warm" } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Color = "Cool" } }, ease = "Linear", transition = 0, width = 1 }
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Forward",
			measure = 16,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 180,
			speed = { Master = "Song" }
		},
		tricks = { { Group = 2 } }
	},
}
