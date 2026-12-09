-- sky, blue, lavender and cyan walking along the wash like ice over four bars — intros and cool bridges
return {
	family = "colour",
	about = "sky, blue, lavender and cyan walking along the wash like ice over four bars — intros and cool bridges",
	kind = "continuous",
	weight = "light",
	tags = { "colour", "cool", "chase" },
	recipe = {
		steps = {
			{ apply = { { Color = "Sky" } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Color = "Blue" } }, ease = "Linear", transition = 0, width = 1 },
			{
				apply = { { Color = "Lavender" } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{ apply = { { Color = "Cyan" } }, ease = "Linear", transition = 0, width = 1 }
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
