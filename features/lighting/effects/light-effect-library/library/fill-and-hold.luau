-- the wash filling light by light over a bar and staying full — a chorus that arrives rather than cuts
return {
	family = "one-shot",
	about = "the wash filling light by light over a bar and staying full — a chorus that arrives rather than cuts",
	kind = "transition",
	weight = "medium",
	tags = { "fill-up", "swell", "section-change" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", -0.7 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			}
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
