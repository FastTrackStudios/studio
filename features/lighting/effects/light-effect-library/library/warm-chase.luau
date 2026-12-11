-- gold, amber, red and pink walking along the wash like a sunset over four bars — outros and warm bridges
return {
	family = "colour",
	about = "gold, amber, red and pink walking along the wash like a sunset over four bars — outros and warm bridges",
	kind = "continuous",
	weight = "light",
	tags = { "colour", "warm", "chase" },
	recipe = {
		steps = {
			{ apply = { { Color = "Gold" } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Color = "Amber" } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Color = "Red" } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Color = "Pink" } }, ease = "Linear", transition = 0, width = 1 }
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Forward",
			measure = 16,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		}
	},
}
