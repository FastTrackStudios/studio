-- the palette's two colours trading places on odds and evens once a bar — breakdowns and post-choruses
return {
	family = "colour",
	about = "the palette's two colours trading places on odds and evens once a bar — breakdowns and post-choruses",
	kind = "continuous",
	weight = "medium",
	tags = { "colour", "odd-even" },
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
			speed = { Master = "Song" }
		},
		tricks = { { Group = 2 } }
	},
}
