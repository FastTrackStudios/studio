-- Hey!: from a tenth to the look over one bar, steepening — the b7 bar that
-- lifts the double chorus into its second pass. A step-table recipe.
return {
	family = "one-shot",
	about = "from a tenth to the look over one bar, steepening at the end — a one-bar lift",
	kind = "build",
	weight = "light",
	tags = { "riser", "lift" },
	song = "Hey!",
	recipe = {
		steps = {
			{ apply = { { Delta = { { "Dimmer", -0.9 } } } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Delta = { { "Dimmer", -0.75 } } } }, ease = "Linear", transition = 1, width = 1 },
			{ apply = { { Delta = { { "Dimmer", -0.5 } } } }, ease = "Linear", transition = 1, width = 1 },
			{ apply = { { Delta = { { "Dimmer", 0 } } } }, ease = "Linear", transition = 1, width = 1 },
		},
		target = { Role = "Wash" },
		timing = { direction = "Forward", measure = 4, once = true, phase_offset_deg = 0, phase_spread_deg = 0, speed = { Master = "Song" } },
	},
}
