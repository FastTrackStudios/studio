-- the hot colour sweeping across the wash over a bar and staying — a section change that wants to be seen arriving
return {
	family = "one-shot",
	about = "the hot colour sweeping across the wash over a bar and staying — a section change that wants to be seen arriving",
	kind = "transition",
	weight = "medium",
	tags = { "colour", "wipe", "section-change" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{ apply = { { Color = "Hot" } }, ease = "Linear", transition = 0, width = 1 }
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Build",
			measure = 4,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		}
	},
}
