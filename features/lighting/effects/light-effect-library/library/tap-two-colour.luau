-- the two colour chase on tap tempo — busking a set with no track running
return {
	family = "colour",
	about = "the two colour chase on tap tempo — busking a set with no track running",
	kind = "continuous",
	weight = "medium",
	tags = { "colour", "tap" },
	recipe = {
		steps = {
			{ apply = { { Color = "Deep" } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Color = "Hot" } }, ease = "Linear", transition = 0, width = 1 }
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Forward",
			measure = 4,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 180,
			speed = { Master = "Tap" }
		},
		tricks = { { Group = 2 } }
	},
}
